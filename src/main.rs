/*!
 * Main interactive CLI orchestrator for the 100% local offline AI secretary.
 *
 * Modules wired together:
 * - F4: Spelling and grammar correction (`text_tasks::correct_text`)
 * - F5 + F6: Mandatory summary + rephrasing/correction pipeline (`text_tasks::summarize_text`)
 * - F1: Offline e-mail drafting only (`email`)
 * - F2 + F3: Portable `.ics` calendar & reminders gated by C7 (`confirmation` + `calendar`)
 */

mod calendar;
mod confirmation;
mod email;
mod llm;
mod text_tasks;
mod time_util;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use calendar::{
    announce_and_list_items, announce_and_search_items, describe_action_short,
    execute_confirmed_write, find_due_reminders, format_write_preview, generate_uid,
    log_refused_write, validate_calendar_item, CalendarItem, CalendarWriteAction, ItemKind,
};
use confirmation::{request_confirmation, ConfirmationDecision, DEFAULT_CONFIRMATION_TIMEOUT};
use email::{generate_email_draft, save_eml_draft, EmailDraftRequest};
use llm::LlamaEngine;
use text_tasks::{correct_text, summarize_text};
use time_util::{is_valid_date, is_valid_time, is_valid_timezone};

/**
 * Centralizes all local data paths inside `SECRETAIRE_DATA_DIR` (defaults to `./data`).
 */
struct AppPaths {
    data_dir: PathBuf,
    model_file: PathBuf,
    calendar_file: PathBuf,
    log_file: PathBuf,
    backups_dir: PathBuf,
    drafts_dir: PathBuf,
}

impl AppPaths {
    fn from_environment() -> Self {
        let base_dir = env::var_os("SECRETAIRE_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("./data"));

        Self {
            model_file: base_dir.join("modele.gguf"),
            calendar_file: base_dir.join("calendar.ics"),
            log_file: base_dir.join("actions.log"),
            backups_dir: base_dir.join("backups"),
            drafts_dir: base_dir.join("drafts"),
            data_dir: base_dir,
        }
    }
}

/**
 * Ensures all working subdirectories exist without using `return` inside a loop.
 */
fn ensure_directories_exist(paths: &AppPaths) -> io::Result<()> {
    let dirs: [&Path; 3] = [
        paths.data_dir.as_path(),
        paths.backups_dir.as_path(),
        paths.drafts_dir.as_path(),
    ];

    let mut index: usize = 0;
    let mut first_error: Option<io::Error> = None;
    while index < dirs.len() && first_error.is_none() {
        if let Err(err) = fs::create_dir_all(dirs[index]) {
            first_error = Some(err);
        }
        index += 1;
    }

    match first_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/**
 * Reads a single trimmed line from stdin after displaying a prompt.
 */
fn read_line_prompt(prompt: &str) -> String {
    print!("{}", prompt);
    let _ = io::stdout().flush();
    let mut input = String::new();
    let _ = io::stdin().read_line(&mut input);
    input.trim().to_string()
}

/**
 * Reads multi-line text until the user enters a single line containing `FIN`.
 *
 * WHY: Real e-mails and texts to summarize often span several paragraphs.
 */
fn read_multiline_text(instruction: &str) -> String {
    println!("{}", instruction);
    println!(
        "(Collez ou tapez votre texte, puis ecrivez FIN seul sur une ligne et appuyez sur Entree.)"
    );

    let mut lines: Vec<String> = Vec::new();
    let mut finished = false;

    while !finished {
        let mut buffer = String::new();
        match io::stdin().read_line(&mut buffer) {
            Ok(0) | Err(_) => finished = true,
            Ok(_) => {
                let trimmed = buffer.trim_end_matches(['\r', '\n']);
                if trimmed == "FIN" {
                    finished = true;
                } else {
                    lines.push(trimmed.to_string());
                }
            }
        }
    }

    lines.join("\n")
}

/**
 * Lazily loads the local GGUF language model only when an AI text task is requested.
 *
 * WHY: Avoids allocating ~3.75 GB of RAM and waiting several seconds when the user
 * only wants to check the calendar or manage reminders.
 */
fn get_or_load_engine<'a>(
    slot: &'a mut Option<LlamaEngine>,
    model_path: &Path,
) -> Result<&'a mut LlamaEngine, String> {
    if slot.is_none() {
        println!(
            "\n[CHARGEMENT] Ouverture du modele local '{}' (100% hors ligne)...",
            model_path.display()
        );
        let loaded = LlamaEngine::load(model_path)?;
        println!("[OK] Modele pret en memoire.");
        *slot = Some(loaded);
    }

    slot.as_mut()
        .ok_or_else(|| "Erreur interne : moteur IA indisponible.".to_string())
}

/**
 * C7h: Prompts repeatedly for a mandatory field so the secretary NEVER guesses missing data.
 */
fn prompt_validated_field<F>(label: &str, current: &str, validator: F, error_hint: &str) -> String
where
    F: Fn(&str) -> bool,
{
    let mut accepted: Option<String> = None;

    while accepted.is_none() {
        let prompt = if current.is_empty() {
            format!("{} : ", label)
        } else {
            format!("{} [actuel: {}] : ", label, current)
        };
        let raw = read_line_prompt(&prompt);
        let candidate = if raw.is_empty() && !current.is_empty() {
            current.to_string()
        } else {
            raw
        };

        if validator(&candidate) {
            accepted = Some(candidate);
        } else {
            println!("[AMBIGUITE / INVALIDE - C7h] {}", error_hint);
        }
    }

    accepted.unwrap_or_default()
}

/**
 * Collects all fields of a calendar event, task, or reminder while enforcing C7h
 * (asks the user instead of guessing missing dates, times, or timezones).
 */
fn collect_calendar_item(kind: ItemKind, existing: Option<&CalendarItem>) -> CalendarItem {
    let default_title = existing.map(|i| i.title.as_str()).unwrap_or("");
    let default_date = existing.map(|i| i.date.as_str()).unwrap_or("");
    let default_time = existing.map(|i| i.time.as_str()).unwrap_or("");
    let default_tz = existing.map(|i| i.timezone.as_str()).unwrap_or("");
    let default_dur = existing
        .map(|i| i.duration_minutes.to_string())
        .unwrap_or_else(|| "30".to_string());
    let default_rem = existing
        .and_then(|i| i.reminder_minutes_before)
        .map(|m| m.to_string())
        .unwrap_or_default();

    let title = prompt_validated_field(
        "Titre",
        default_title,
        |s| !s.trim().is_empty(),
        "Le titre ne peut pas etre vide.",
    );
    let date = prompt_validated_field(
        "Date (AAAA-MM-JJ)",
        default_date,
        is_valid_date,
        "Indiquez une date valide, par exemple 2026-12-15.",
    );
    let time = prompt_validated_field(
        "Heure (HH:MM, format 24h)",
        default_time,
        is_valid_time,
        "Indiquez une heure valide, par exemple 14:30.",
    );
    let timezone = prompt_validated_field(
        "Fuseau horaire (ex. Europe/Paris, Europe/Brussels, +01:00, UTC)",
        default_tz,
        is_valid_timezone,
        "Indiquez explicitement votre fuseau horaire (ex. +01:00 ou Europe/Paris).",
    );
    let duration_str = prompt_validated_field(
        "Duree en minutes (entier > 0)",
        &default_dur,
        |s| s.parse::<u32>().map(|v| v > 0).unwrap_or(false),
        "Entrez un nombre entier superieur a 0 (ex. 30 ou 60).",
    );
    let duration_minutes: u32 = duration_str.parse().unwrap_or(30);

    let reminder_prompt = if kind == ItemKind::Task && default_rem.is_empty() {
        "Rappel en minutes avant (ex. 0 pour a l'heure exacte, 15 pour 15 min avant, vide = aucun) : "
            .to_string()
    } else if default_rem.is_empty() {
        "Rappel en minutes avant (vide = aucun rappel, ex. 15) : ".to_string()
    } else {
        format!(
            "Rappel en minutes avant [actuel: {}, tapez 'aucun' pour retirer] : ",
            default_rem
        )
    };
    let rem_raw = read_line_prompt(&reminder_prompt);
    let reminder_minutes_before = if rem_raw.eq_ignore_ascii_case("aucun") {
        None
    } else if rem_raw.is_empty() {
        existing.and_then(|i| i.reminder_minutes_before)
    } else {
        rem_raw.parse::<u32>().ok()
    };

    let uid = existing
        .map(|i| i.uid.clone())
        .unwrap_or_else(|| generate_uid(1));

    CalendarItem {
        uid,
        kind,
        title,
        date,
        time,
        timezone,
        duration_minutes,
        reminder_minutes_before,
    }
}

/**
 * Runs the complete C7 write workflow (announce -> preview -> confirm/modify/refuse ->
 * backup -> atomic write -> report -> audit log).
 */
fn run_calendar_write_flow(paths: &AppPaths, initial_action: CalendarWriteAction) {
    let mut current_action = initial_action;
    let mut flow_done = false;

    while !flow_done {
        let preview = format_write_preview(&current_action, &paths.calendar_file);
        let short_summary = describe_action_short(&current_action);
        let announcement = format!(
            "Je m'apprete a modifier votre calendrier local ({}).",
            short_summary
        );

        let decision = request_confirmation(
            &announcement,
            &preview,
            &short_summary,
            DEFAULT_CONFIRMATION_TIMEOUT,
        );

        match decision {
            ConfirmationDecision::Confirmed(token) => {
                match execute_confirmed_write(
                    &paths.calendar_file,
                    &paths.backups_dir,
                    &paths.log_file,
                    current_action.clone(),
                    token,
                ) {
                    Ok(report) => {
                        println!("\n[SUCCES - C7d] Action executee : {}", report.summary);
                        println!("  Fichier mis a jour : {}", report.target_file.display());
                        println!("  Sauvegarde creee   : {}", report.backup_file.display());
                        println!(
                            "  Pour annuler       : cp '{}' '{}'",
                            report.backup_file.display(),
                            report.target_file.display()
                        );
                    }
                    Err(err) => {
                        eprintln!("\n[ERREUR - C7d] Ecriture non effectuee : {}", err);
                    }
                }
                flow_done = true;
            }
            ConfirmationDecision::Refused { reason } => {
                println!(
                    "\n[ANNULE - C7b/d] Aucune modification ecrite dans le calendrier ({}).",
                    reason
                );
                let _ = log_refused_write(&paths.log_file, &short_summary, &reason);
                flow_done = true;
            }
            ConfirmationDecision::ModifyRequested => {
                println!("\n[MODIFICATION] Ajustons les champs avant nouvelle confirmation :");
                match &current_action {
                    CalendarWriteAction::Add(item) => {
                        let updated = collect_calendar_item(item.kind, Some(item));
                        current_action = CalendarWriteAction::Add(updated);
                    }
                    CalendarWriteAction::Modify {
                        target_uid,
                        updated,
                    } => {
                        let edited = collect_calendar_item(updated.kind, Some(updated));
                        current_action = CalendarWriteAction::Modify {
                            target_uid: target_uid.clone(),
                            updated: edited,
                        };
                    }
                    CalendarWriteAction::Delete { .. } => {
                        println!(
                            "Une suppression ne comporte pas de champs a modifier ; choisissez yes ou no."
                        );
                    }
                }
            }
        }
    }
}

/**
 * Displays a readable list of calendar items in French.
 */
fn display_calendar_items(items: &[CalendarItem]) {
    if items.is_empty() {
        println!("(Aucun evenement, tache ou rappel enregistre.)");
    } else {
        for item in items {
            let rem_text = match item.reminder_minutes_before {
                Some(m) => format!(" | Rappel: {} min avant", m),
                None => String::new(),
            };
            println!(
                " - [{}] {} | {} a {} ({}) | {} min{} | UID={}",
                item.kind.label_fr(),
                item.title,
                item.date,
                item.time,
                item.timezone,
                item.duration_minutes,
                rem_text,
                item.uid
            );
        }
    }
}

/**
 * F3: Displays any due reminders immediately using terminal alert + bell (`\x07`).
 */
fn display_due_reminders(paths: &AppPaths) {
    if let Ok(due_list) = find_due_reminders(&paths.calendar_file, None) {
        if !due_list.is_empty() {
            print!("\x07");
            let _ = io::stdout().flush();
            println!("\n*** RAPPELS ACTIFS (F3) ***");
            for due in due_list {
                println!(
                    "  [!] {} — prevu le {} a {} ({}) [alerte {} min avant]",
                    due.item.title,
                    due.item.date,
                    due.item.time,
                    due.item.timezone,
                    due.minutes_before
                );
            }
            println!("***************************");
        }
    }
}

/**
 * Handles F4 (spelling & grammar correction).
 */
fn handle_f4_correction(engine_slot: &mut Option<LlamaEngine>, paths: &AppPaths) {
    let text = read_multiline_text("\n--- F4 : Correction orthographique et grammaticale ---");
    match get_or_load_engine(engine_slot, &paths.model_file) {
        Ok(engine) => match correct_text(engine, &text) {
            Ok(corrected) => {
                println!(
                    "\n=== Texte corrige (F4) ===\n{}\n==========================",
                    corrected
                );
            }
            Err(err) => eprintln!("[ERREUR F4] {}", err),
        },
        Err(err) => eprintln!("[ERREUR MODELE] {}", err),
    }
}

/**
 * Handles F5 + F6 (summary with mandatory rephrasing + correction pipeline).
 */
fn handle_f5_f6_summary(engine_slot: &mut Option<LlamaEngine>, paths: &AppPaths) {
    let text = read_multiline_text("\n--- F5 + F6 : Resume avec reformulation et correction ---");
    match get_or_load_engine(engine_slot, &paths.model_file) {
        Ok(engine) => {
            println!("[PIPELINE] Etape 1/2 : Resume initial (F5)...");
            println!("[PIPELINE] Etape 2/2 : Reformulation + correction obligatoire (F6)...");
            match summarize_text(engine, &text) {
                Ok(verified) => {
                    println!(
                        "\n=== Resume final verifie ({} -> {}) ===",
                        verified.pipeline_steps_executed[0], verified.pipeline_steps_executed[1]
                    );
                    println!("{}", verified.final_text);
                    println!("==========================================");
                }
                Err(err) => eprintln!("[ERREUR F5/F6] {}", err),
            }
        }
        Err(err) => eprintln!("[ERREUR MODELE] {}", err),
    }
}

/**
 * Handles F1 (e-mail drafting ONLY — never sends).
 */
fn handle_f1_email_draft(engine_slot: &mut Option<LlamaEngine>, paths: &AppPaths) {
    println!("\n--- F1 : Brouillon d'e-mail (JAMAIS envoye - regle C6) ---");
    let recipient = read_line_prompt("Destinataire (optionnel, ex. nom@exemple.fr) : ");
    let subject = read_line_prompt("Objet de l'e-mail : ");
    let tone = read_line_prompt("Ton souhaite (ex. formel, courtois, amical) : ");
    let key_points = read_multiline_text("Points cles a mentionner dans l'e-mail :");

    let request = EmailDraftRequest {
        recipient,
        subject,
        key_points,
        tone,
    };

    match get_or_load_engine(engine_slot, &paths.model_file) {
        Ok(engine) => match generate_email_draft(engine, &request) {
            Ok(draft) => {
                println!("\n=== Brouillon pret a copier (NON ENVOYE) ===");
                println!("Objet : {}", draft.subject);
                println!("--------------------------------------------");
                println!("{}", draft.body);
                println!("============================================");

                let save_choice = read_line_prompt(
                    "Enregistrer aussi en fichier brouillon standard .eml ? [yes / no] : ",
                );
                if save_choice.eq_ignore_ascii_case("yes") {
                    match save_eml_draft(&paths.drafts_dir, &draft) {
                        Ok(saved_path) => {
                            println!(
                                "[OK] Brouillon enregistre localement : {} (aucun envoi effectue).",
                                saved_path.display()
                            );
                        }
                        Err(err) => {
                            eprintln!("[ERREUR] Impossible de sauvegarder le .eml : {}", err)
                        }
                    }
                }
            }
            Err(err) => eprintln!("[ERREUR F1] {}", err),
        },
        Err(err) => eprintln!("[ERREUR MODELE] {}", err),
    }
}

/**
 * Handles F2 + F3 calendar and reminder menu actions.
 */
fn handle_calendar_menu(paths: &AppPaths) {
    println!("\n--- F2 / F3 : Calendrier local (.ics) et Rappels ---");
    println!("  1. Lister tous les evenements, taches et rappels (lecture)");
    println!("  2. Rechercher dans le calendrier (lecture)");
    println!("  3. Ajouter un evenement (F2 - soumis a confirmation C7)");
    println!("  4. Ajouter une tache ou un rappel local (F2/F3 - soumis a confirmation C7)");
    println!("  5. Modifier un element existant par UID (soumis a confirmation C7)");
    println!("  6. Supprimer un element existant par UID (soumis a confirmation C7)");
    println!("  7. Lancer la veille des rappels (verifie toutes les 30s, 5 cycles)");

    let sub_choice = read_line_prompt("Votre choix (1-7) : ");
    match sub_choice.as_str() {
        "1" => match announce_and_list_items(&paths.calendar_file, &paths.log_file) {
            Ok(items) => display_calendar_items(&items),
            Err(err) => eprintln!("[ERREUR] {}", err),
        },
        "2" => {
            let query = read_line_prompt("Mot-cle ou date a rechercher : ");
            match announce_and_search_items(&paths.calendar_file, &paths.log_file, &query) {
                Ok(items) => display_calendar_items(&items),
                Err(err) => eprintln!("[ERREUR] {}", err),
            }
        }
        "3" => {
            let item = collect_calendar_item(ItemKind::Event, None);
            if validate_calendar_item(&item).is_ok() {
                run_calendar_write_flow(paths, CalendarWriteAction::Add(item));
            }
        }
        "4" => {
            let item = collect_calendar_item(ItemKind::Task, None);
            if validate_calendar_item(&item).is_ok() {
                run_calendar_write_flow(paths, CalendarWriteAction::Add(item));
            }
        }
        "5" => {
            let uid = read_line_prompt("Identifiant UID de l'element a modifier : ");
            match announce_and_list_items(&paths.calendar_file, &paths.log_file) {
                Ok(items) => {
                    let existing = items.iter().find(|it| it.uid == uid);
                    match existing {
                        Some(found) => {
                            let updated = collect_calendar_item(found.kind, Some(found));
                            run_calendar_write_flow(
                                paths,
                                CalendarWriteAction::Modify {
                                    target_uid: uid,
                                    updated,
                                },
                            );
                        }
                        None => println!("[INFO] Aucun element trouve avec l'UID '{}'.", uid),
                    }
                }
                Err(err) => eprintln!("[ERREUR] {}", err),
            }
        }
        "6" => {
            let uid = read_line_prompt("Identifiant UID de l'element a supprimer : ");
            if !uid.is_empty() {
                run_calendar_write_flow(paths, CalendarWriteAction::Delete { target_uid: uid });
            }
        }
        "7" => {
            println!(
                "[VEILLE RAPPELS - F3] Surveillance locale (5 verifications toutes les 30s)..."
            );
            let mut cycle: u32 = 0;
            while cycle < 5 {
                display_due_reminders(paths);
                cycle += 1;
                if cycle < 5 {
                    thread::sleep(Duration::from_secs(30));
                }
            }
            println!("[VEILLE RAPPELS] Fin de la session de surveillance.");
        }
        _ => println!("Choix non reconnu, retour au menu principal."),
    }
}

/**
 * Entry point: initializes local directories, checks due reminders, and runs the menu loop.
 */
fn main() -> ExitCode {
    let paths = AppPaths::from_environment();
    if let Err(err) = ensure_directories_exist(&paths) {
        eprintln!(
            "[ERREUR] Impossible de preparer les dossiers locaux : {}",
            err
        );
        return ExitCode::FAILURE;
    }

    println!("============================================================");
    println!("  SECRETAIRE IA LOCAL (100% hors ligne | <= 8 Go RAM)");
    println!("  Donnees : {}", paths.data_dir.display());
    println!("============================================================");

    let mut engine_slot: Option<LlamaEngine> = None;
    let mut running = true;

    while running {
        display_due_reminders(&paths);
        println!("\nMenu principal :");
        println!("  1. [F4]      Corriger un texte (orthographe / grammaire)");
        println!("  2. [F5 + F6] Resumer un texte (avec reformulation + correction)");
        println!("  3. [F1]      Rediger un brouillon d'e-mail (jamais envoye)");
        println!("  4. [F2 + F3] Calendrier local et rappels (proteges par C7)");
        println!("  5.           Quitter");

        let choice = read_line_prompt("\nVotre choix (1-5) : ");
        match choice.as_str() {
            "1" => handle_f4_correction(&mut engine_slot, &paths),
            "2" => handle_f5_f6_summary(&mut engine_slot, &paths),
            "3" => handle_f1_email_draft(&mut engine_slot, &paths),
            "4" => handle_calendar_menu(&paths),
            "5" => {
                println!(
                    "Au revoir. Toutes vos donnees restent localement dans {}.",
                    paths.data_dir.display()
                );
                running = false;
            }
            _ => println!("Veuillez choisir un numero entre 1 et 5."),
        }
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;
