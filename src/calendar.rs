/*!
 * F2 (Local Calendar) and F3 (Local Reminders) using the portable IETF RFC 5545
 * iCalendar (`.ics`) format, strictly protected by the C7 Confirmation Gate.
 *
 * GUARANTEES ENFORCED HERE:
 * - C7c: Read operations announce what they are about to do and write to `actions.log`.
 * - C7e: Every write creates a timestamped backup in `backups/` BEFORE touching `calendar.ics`.
 * - C7f: `execute_confirmed_write` requires a `Confirmation` token by value (impossible to forge).
 * - C7g: Every read, confirmed write, and refused write is recorded in `actions.log`.
 * - C7h: Validation rejects missing date, time, timezone, or title instead of guessing.
 */

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::confirmation::Confirmation;
use crate::time_util::{
    current_unix_seconds, current_utc_datetime, format_filename_stamp, format_ics_utc_stamp,
    format_iso_utc, is_valid_date, is_valid_time, is_valid_timezone, parse_ics_local_datetime,
    to_ics_local_datetime, to_unix_seconds_for_reminder,
};

/**
 * Distinguishes between a calendar event (`VEVENT`) and a task/reminder (`VTODO`).
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Event,
    Task,
}

impl ItemKind {
    pub fn label_fr(self) -> &'static str {
        match self {
            ItemKind::Event => "Evenement (VEVENT)",
            ItemKind::Task => "Tache / Rappel (VTODO)",
        }
    }

    fn ics_block_name(self) -> &'static str {
        match self {
            ItemKind::Event => "VEVENT",
            ItemKind::Task => "VTODO",
        }
    }
}

/**
 * Represents a single local calendar event, task, or reminder stored in `calendar.ics`.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarItem {
    pub uid: String,
    pub kind: ItemKind,
    pub title: String,
    pub date: String,
    pub time: String,
    pub timezone: String,
    pub duration_minutes: u32,
    pub reminder_minutes_before: Option<u32>,
}

/**
 * Supported write operations on `calendar.ics` (all gated by C7).
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarWriteAction {
    Add(CalendarItem),
    Modify {
        target_uid: String,
        updated: CalendarItem,
    },
    Delete {
        target_uid: String,
    },
}

/**
 * Report returned after a confirmed write succeeds (C7d).
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReport {
    pub summary: String,
    pub target_file: PathBuf,
    pub backup_file: PathBuf,
}

/**
 * Represents a reminder that is currently due (F3).
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReminder {
    pub item: CalendarItem,
    pub minutes_before: u32,
}

/**
 * Generates a unique local identifier (`UID`) as required by RFC 5545 section 3.8.4.7.
 */
pub fn generate_uid(sequence_hint: usize) -> String {
    let stamp = format_filename_stamp(&current_utc_datetime());
    format!("sec-{}-{}@local", stamp, sequence_hint)
}

/**
 * C7h: Validates all mandatory fields so the secretary never guesses missing data.
 * Returns a list of missing or invalid field explanations.
 */
pub fn validate_calendar_item(item: &CalendarItem) -> Result<(), Vec<String>> {
    let mut errors: Vec<String> = Vec::new();

    if item.title.trim().is_empty() {
        errors.push("Titre manquant.".to_string());
    }
    if !is_valid_date(&item.date) {
        errors.push(
            "Date manquante ou invalide (format attendu : AAAA-MM-JJ, ex. 2026-12-15).".to_string(),
        );
    }
    if !is_valid_time(&item.time) {
        errors.push("Heure manquante ou invalide (format attendu : HH:MM, ex. 14:30).".to_string());
    }
    if !is_valid_timezone(&item.timezone) {
        errors.push(
            "Fuseau horaire manquant ou invalide (ex. Europe/Paris, Europe/Brussels, +01:00, UTC)."
                .to_string(),
        );
    }
    if item.duration_minutes == 0 {
        errors.push("Duree invalide (doit etre superieure a 0 minute).".to_string());
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/**
 * C7b: Formats the EXACT data that will be written so the user can verify every field
 * before answering `yes`, `no`, or `modify`.
 */
pub fn format_write_preview(action: &CalendarWriteAction, target_file: &Path) -> String {
    match action {
        CalendarWriteAction::Add(item) => format!(
            "  Operation     : AJOUT\n\
               Type          : {}\n\
               Identifiant   : {}\n\
               Titre         : {}\n\
               Date          : {}\n\
               Heure         : {} ({})\n\
               Duree         : {} min\n\
               Rappel        : {}\n\
               Fichier cible : {}",
            item.kind.label_fr(),
            item.uid,
            item.title,
            item.date,
            item.time,
            item.timezone,
            item.duration_minutes,
            format_reminder_label(item.reminder_minutes_before),
            target_file.display()
        ),
        CalendarWriteAction::Modify {
            target_uid,
            updated,
        } => format!(
            "  Operation     : MODIFICATION de l'identifiant {}\n\
               Type          : {}\n\
               Nouveau titre : {}\n\
               Date          : {}\n\
               Heure         : {} ({})\n\
               Duree         : {} min\n\
               Rappel        : {}\n\
               Fichier cible : {}",
            target_uid,
            updated.kind.label_fr(),
            updated.title,
            updated.date,
            updated.time,
            updated.timezone,
            updated.duration_minutes,
            format_reminder_label(updated.reminder_minutes_before),
            target_file.display()
        ),
        CalendarWriteAction::Delete { target_uid } => format!(
            "  Operation     : SUPPRESSION definitive\n\
               Identifiant   : {}\n\
               Fichier cible : {}",
            target_uid,
            target_file.display()
        ),
    }
}

/**
 * Produces a short single-line summary for audit logs and confirmation metadata.
 */
pub fn describe_action_short(action: &CalendarWriteAction) -> String {
    match action {
        CalendarWriteAction::Add(item) => {
            format!(
                "AJOUT {} '{}' le {} a {} ({})",
                item.kind.ics_block_name(),
                item.title,
                item.date,
                item.time,
                item.timezone
            )
        }
        CalendarWriteAction::Modify {
            target_uid,
            updated,
        } => {
            format!(
                "MODIFICATION {} -> '{}' le {} a {}",
                target_uid, updated.title, updated.date, updated.time
            )
        }
        CalendarWriteAction::Delete { target_uid } => {
            format!("SUPPRESSION {}", target_uid)
        }
    }
}

/**
 * Formats an optional reminder lead time in French.
 */
fn format_reminder_label(reminder: Option<u32>) -> String {
    match reminder {
        Some(0) => "A l'heure exacte (0 min avant)".to_string(),
        Some(mins) => format!("{} minutes avant", mins),
        None => "Aucun rappel".to_string(),
    }
}

/**
 * Escapes special characters in RFC 5545 TEXT values (section 3.3.11).
 */
fn escape_ics_text(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            ';' => escaped.push_str("\\;"),
            ',' => escaped.push_str("\\,"),
            '\n' => escaped.push_str("\\n"),
            '\r' => {}
            other => escaped.push(other),
        }
    }
    escaped
}

/**
 * Unescapes RFC 5545 TEXT values back to normal UTF-8 text.
 */
fn unescape_ics_text(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars();
    let mut next_char = chars.next();

    while let Some(ch) = next_char {
        if ch == '\\' {
            match chars.next() {
                Some('n') | Some('N') => result.push('\n'),
                Some('\\') => result.push('\\'),
                Some(';') => result.push(';'),
                Some(',') => result.push(','),
                Some(other) => {
                    result.push('\\');
                    result.push(other);
                }
                None => result.push('\\'),
            }
        } else {
            result.push(ch);
        }
        next_char = chars.next();
    }

    result
}

/**
 * Serializes all calendar items into a portable RFC 5545 `.ics` file string.
 *
 * WHY: Uses CRLF (`\r\n`) line endings as mandated by RFC 5545 section 3.1.
 */
pub fn serialize_ics(items: &[CalendarItem]) -> String {
    let stamp = format_ics_utc_stamp(&current_utc_datetime());
    let mut out = String::with_capacity(items.len() * 280 + 128);

    out.push_str("BEGIN:VCALENDAR\r\n");
    out.push_str("VERSION:2.0\r\n");
    out.push_str("PRODID:-//Secretaire IA Local//FR\r\n");
    out.push_str("CALSCALE:GREGORIAN\r\n");

    for item in items {
        let block = item.kind.ics_block_name();
        let dt_local = to_ics_local_datetime(&item.date, &item.time);
        let title_escaped = escape_ics_text(&item.title);

        out.push_str(&format!("BEGIN:{}\r\n", block));
        out.push_str(&format!("UID:{}\r\n", escape_ics_text(&item.uid)));
        out.push_str(&format!("DTSTAMP:{}\r\n", stamp));
        out.push_str(&format!("SUMMARY:{}\r\n", title_escaped));

        match item.kind {
            ItemKind::Event => {
                out.push_str(&format!("DTSTART;TZID={}:{}\r\n", item.timezone, dt_local));
                out.push_str(&format!("DURATION:PT{}M\r\n", item.duration_minutes));
            }
            ItemKind::Task => {
                out.push_str(&format!("DUE;TZID={}:{}\r\n", item.timezone, dt_local));
                out.push_str(&format!("X-DURATION-MIN:{}\r\n", item.duration_minutes));
                out.push_str("STATUS:NEEDS-ACTION\r\n");
            }
        }

        if let Some(minutes_before) = item.reminder_minutes_before {
            out.push_str("BEGIN:VALARM\r\n");
            out.push_str("ACTION:DISPLAY\r\n");
            out.push_str(&format!("TRIGGER:-PT{}M\r\n", minutes_before));
            out.push_str(&format!("DESCRIPTION:Rappel: {}\r\n", title_escaped));
            out.push_str("END:VALARM\r\n");
        }

        out.push_str(&format!("END:{}\r\n", block));
    }

    out.push_str("END:VCALENDAR\r\n");
    out
}

/**
 * Parses an RFC 5545 `.ics` file content into `CalendarItem` entries.
 *
 * WHY: Traverses every line once in O(n) time without regexes or external parsers.
 */
pub fn parse_ics(content: &str) -> Vec<CalendarItem> {
    let mut items: Vec<CalendarItem> = Vec::new();
    let mut current: Option<CalendarItem> = None;
    let mut inside_alarm = false;

    for raw_line in content.lines() {
        let line = raw_line.trim_end_matches('\r');

        if line == "BEGIN:VEVENT" {
            current = Some(empty_item(ItemKind::Event));
            inside_alarm = false;
        } else if line == "BEGIN:VTODO" {
            current = Some(empty_item(ItemKind::Task));
            inside_alarm = false;
        } else if line == "BEGIN:VALARM" {
            inside_alarm = true;
        } else if line == "END:VALARM" {
            inside_alarm = false;
        } else if line == "END:VEVENT" || line == "END:VTODO" {
            if let Some(finished) = current.take() {
                if !finished.uid.is_empty() && !finished.title.is_empty() {
                    items.push(finished);
                }
            }
            inside_alarm = false;
        } else if let Some(ref mut item) = current {
            apply_ics_line(item, line, inside_alarm);
        }
    }

    items
}

/**
 * Creates a blank placeholder item while parsing an `.ics` component block.
 */
fn empty_item(kind: ItemKind) -> CalendarItem {
    CalendarItem {
        uid: String::new(),
        kind,
        title: String::new(),
        date: String::new(),
        time: String::new(),
        timezone: "UTC".to_string(),
        duration_minutes: 30,
        reminder_minutes_before: None,
    }
}

/**
 * Applies a single RFC 5545 property line to the item currently being parsed.
 */
fn apply_ics_line(item: &mut CalendarItem, line: &str, inside_alarm: bool) {
    if inside_alarm {
        if let Some(raw_trigger) = line.strip_prefix("TRIGGER:-PT") {
            if let Some(minutes_str) = raw_trigger.strip_suffix('M') {
                if let Ok(mins) = minutes_str.parse::<u32>() {
                    item.reminder_minutes_before = Some(mins);
                }
            }
        }
    } else if let Some(uid) = line.strip_prefix("UID:") {
        item.uid = unescape_ics_text(uid);
    } else if let Some(summary) = line.strip_prefix("SUMMARY:") {
        item.title = unescape_ics_text(summary);
    } else if let Some(dur) = line.strip_prefix("DURATION:PT") {
        if let Some(minutes_str) = dur.strip_suffix('M') {
            if let Ok(mins) = minutes_str.parse::<u32>() {
                item.duration_minutes = mins;
            }
        }
    } else if let Some(dur) = line.strip_prefix("X-DURATION-MIN:") {
        if let Ok(mins) = dur.parse::<u32>() {
            item.duration_minutes = mins;
        }
    } else if line.starts_with("DTSTART") || line.starts_with("DUE") {
        if let Some((left, value)) = line.split_once(':') {
            if let Some(tz_part) = left.split("TZID=").nth(1) {
                item.timezone = tz_part.to_string();
            }
            if let Some((date, time)) = parse_ics_local_datetime(value) {
                item.date = date;
                item.time = time;
            }
        }
    }
}

/**
 * Reads all items from `calendar_path`, returning an empty list if the file does not exist yet.
 */
fn load_items_from_disk(calendar_path: &Path) -> io::Result<Vec<CalendarItem>> {
    if !calendar_path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(calendar_path)?;
    Ok(parse_ics(&content))
}

/**
 * C7g: Appends one timestamped line to the local calendar audit log (`actions.log`).
 */
pub fn append_audit_log(
    log_path: &Path,
    action_type: &str,
    decision: &str,
    details: &str,
) -> io::Result<()> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let timestamp = format_iso_utc(&current_utc_datetime());
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;

    writeln!(
        file,
        "{} | {} | {} | {}",
        timestamp,
        action_type,
        decision,
        details.replace(['\r', '\n'], " ")
    )
}

/**
 * C7g: Logs a refused write attempt (no, empty input, unknown input, or timeout).
 */
pub fn log_refused_write(log_path: &Path, action_summary: &str, reason: &str) -> io::Result<()> {
    append_audit_log(
        log_path,
        "WRITE",
        "REFUSED",
        &format!("{} (motif: {})", action_summary, reason),
    )
}

/**
 * C7c: Announces a calendar READ operation before running it, reads `calendar.ics`,
 * and logs the read in `actions.log`.
 */
pub fn announce_and_list_items(
    calendar_path: &Path,
    log_path: &Path,
) -> Result<Vec<CalendarItem>, String> {
    println!(
        "[ANNONCE LECTURE - C7c] Je vais lire le fichier '{}' pour lister vos evenements, taches et rappels.",
        calendar_path.display()
    );

    let items = load_items_from_disk(calendar_path)
        .map_err(|err| format!("Erreur lecture calendrier : {}", err))?;

    let _ = append_audit_log(
        log_path,
        "READ",
        "EXECUTED",
        &format!("Liste complete ({} element(s))", items.len()),
    );

    Ok(items)
}

/**
 * C7c: Announces a calendar SEARCH operation before running it, filters matching items,
 * and logs the search in `actions.log`.
 */
pub fn announce_and_search_items(
    calendar_path: &Path,
    log_path: &Path,
    keyword: &str,
) -> Result<Vec<CalendarItem>, String> {
    let needle = keyword.trim().to_ascii_lowercase();
    println!(
        "[ANNONCE LECTURE - C7c] Je vais lire '{}' pour rechercher '{}'.",
        calendar_path.display(),
        keyword.trim()
    );

    let all_items = load_items_from_disk(calendar_path)
        .map_err(|err| format!("Erreur lecture calendrier : {}", err))?;

    let mut matches: Vec<CalendarItem> = Vec::new();
    for item in all_items {
        let in_title = item.title.to_ascii_lowercase().contains(&needle);
        let in_date = item.date.contains(&needle);
        let in_uid = item.uid.to_ascii_lowercase().contains(&needle);
        if in_title || in_date || in_uid {
            matches.push(item);
        }
    }

    let _ = append_audit_log(
        log_path,
        "READ",
        "EXECUTED",
        &format!(
            "Recherche '{}' ({} resultat(s))",
            keyword.trim(),
            matches.len()
        ),
    );

    Ok(matches)
}

/**
 * C7e: Creates a timestamped backup copy BEFORE modifying `calendar.ics`.
 *
 * WHY: Even on the very first write (when `calendar.ics` does not exist yet), we write
 * a valid empty `.ics.bak` snapshot so the user can always restore to the previous state
 * and every write is guaranteed to produce a backup file.
 */
fn create_backup_before_write(calendar_path: &Path, backups_dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(backups_dir)?;
    let stamp = format_filename_stamp(&current_utc_datetime());

    let mut suffix: u32 = 0;
    let mut backup_path = backups_dir.join(format!("calendar_{}.ics.bak", stamp));
    while backup_path.exists() {
        suffix += 1;
        backup_path = backups_dir.join(format!("calendar_{}_{}.ics.bak", stamp, suffix));
    }

    if calendar_path.exists() {
        fs::copy(calendar_path, &backup_path)?;
    } else {
        let empty_calendar = serialize_ics(&[]);
        fs::write(&backup_path, empty_calendar.as_bytes())?;
    }

    Ok(backup_path)
}

/**
 * Writes `content` to a temporary file and atomically renames it over `target_path`.
 *
 * WHY: Prevents half-written or corrupted `.ics` files if the process is interrupted.
 */
fn write_file_atomically(target_path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let temp_path = target_path.with_extension("ics.tmp");
    fs::write(&temp_path, content.as_bytes())?;
    fs::rename(&temp_path, target_path)
}

/**
 * C7f: Executes a calendar WRITE action.
 *
 * IMPOSSIBLE TO CALL WITHOUT CONFIRMATION:
 * The `confirmation: Confirmation` parameter can only be created inside `confirmation.rs`
 * after the user explicitly typed "yes". Passing it by value consumes it so it cannot
 * be reused for a second write.
 */
pub fn execute_confirmed_write(
    calendar_path: &Path,
    backups_dir: &Path,
    log_path: &Path,
    action: CalendarWriteAction,
    confirmation: Confirmation,
) -> Result<WriteReport, String> {
    let action_summary = confirmation.action_summary().to_string();

    /* Step 1 (C7e): Always create a backup BEFORE modifying the calendar file. */
    let backup_file = create_backup_before_write(calendar_path, backups_dir).map_err(|err| {
        format!(
            "Echec creation de la sauvegarde (ecriture annulee) : {}",
            err
        )
    })?;

    /* Step 2: Load current calendar state. */
    let mut items = load_items_from_disk(calendar_path)
        .map_err(|err| format!("Echec lecture calendrier avant ecriture : {}", err))?;

    /* Step 3: Apply the requested mutation in memory. */
    let apply_result: Result<(), String> = match action {
        CalendarWriteAction::Add(new_item) => {
            if let Err(errors) = validate_calendar_item(&new_item) {
                Err(format!("Donnees invalides : {}", errors.join(" ")))
            } else {
                items.push(new_item);
                Ok(())
            }
        }
        CalendarWriteAction::Modify {
            target_uid,
            updated,
        } => {
            if let Err(errors) = validate_calendar_item(&updated) {
                Err(format!("Donnees invalides : {}", errors.join(" ")))
            } else {
                let mut index: usize = 0;
                let mut found = false;
                while index < items.len() && !found {
                    if items[index].uid == target_uid {
                        items[index] = updated.clone();
                        found = true;
                    }
                    index += 1;
                }
                if found {
                    Ok(())
                } else {
                    Err(format!(
                        "Aucun element trouve avec l'identifiant '{}'.",
                        target_uid
                    ))
                }
            }
        }
        CalendarWriteAction::Delete { target_uid } => {
            let initial_len = items.len();
            items.retain(|item| item.uid != target_uid);
            if items.len() < initial_len {
                Ok(())
            } else {
                Err(format!(
                    "Aucun element trouve avec l'identifiant '{}'.",
                    target_uid
                ))
            }
        }
    };

    if let Err(err) = apply_result {
        let _ = append_audit_log(
            log_path,
            "WRITE",
            "CONFIRMED_ERROR",
            &format!("{} (erreur: {})", action_summary, err),
        );
        return Err(err);
    }

    /* Step 4: Serialize to RFC 5545 `.ics` and write atomically. */
    let serialized = serialize_ics(&items);
    if let Err(err) = write_file_atomically(calendar_path, &serialized) {
        let _ = append_audit_log(
            log_path,
            "WRITE",
            "CONFIRMED_ERROR",
            &format!("{} (erreur disque: {})", action_summary, err),
        );
        return Err(format!("Echec ecriture du fichier calendrier : {}", err));
    }

    /* Step 5 (C7g): Record the confirmed write and backup path in `actions.log`. */
    let _ = append_audit_log(
        log_path,
        "WRITE",
        "CONFIRMED",
        &format!("{} | backup={}", action_summary, backup_file.display()),
    );

    /* Explicitly consume the single-use confirmation token. */
    drop(confirmation);

    Ok(WriteReport {
        summary: action_summary,
        target_file: calendar_path.to_path_buf(),
        backup_file,
    })
}

/**
 * F3: Checks which items in `calendar.ics` have a reminder currently due
 * (within the window `[event_time - minutes_before, event_time + 15 min]`).
 */
pub fn find_due_reminders(
    calendar_path: &Path,
    now_unix_seconds: Option<i64>,
) -> Result<Vec<DueReminder>, String> {
    let items = load_items_from_disk(calendar_path)
        .map_err(|err| format!("Erreur lecture rappels : {}", err))?;

    let now = now_unix_seconds.unwrap_or_else(|| current_unix_seconds() as i64);
    let mut due: Vec<DueReminder> = Vec::new();

    for item in items {
        if let Some(minutes_before) = item.reminder_minutes_before {
            if let Some(event_epoch) =
                to_unix_seconds_for_reminder(&item.date, &item.time, &item.timezone)
            {
                let trigger_epoch = event_epoch - (minutes_before as i64) * 60;
                let expiration_epoch = event_epoch + 15 * 60;
                if now >= trigger_epoch && now <= expiration_epoch {
                    due.push(DueReminder {
                        item,
                        minutes_before,
                    });
                }
            }
        }
    }

    Ok(due)
}
