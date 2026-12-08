/*!
 * Automated verification suite (zero external test dependencies, Constraint C3).
 *
 * WHY THIS EXISTS:
 * Proves mechanically that:
 * 1. Rule C7 cannot be bypassed (no / empty / unknown / timeout keep the file untouched;
 *    only "yes" writes exact announced data, creates a backup every time, and logs everything).
 * 2. Feature F6 always executes the two-stage summary -> rephrase/correct pipeline.
 * 3. Feature F1 produces valid RFC 5322 `.eml` drafts marked `X-Unsent: 1`.
 * 4. Features F2 and F3 serialize/parse valid RFC 5545 `.ics` files and trigger due reminders.
 */

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::calendar::{
    announce_and_list_items, announce_and_search_items, describe_action_short,
    execute_confirmed_write, find_due_reminders, format_write_preview, log_refused_write,
    parse_ics, serialize_ics, validate_calendar_item, CalendarItem, CalendarWriteAction, ItemKind,
};
use crate::confirmation::{evaluate_confirmation_input, ConfirmationDecision};
use crate::email::{generate_email_draft, save_eml_draft, EmailDraftRequest};
use crate::llm::TextEngine;
use crate::text_tasks::{correct_text, summarize_text};
use crate::time_util::to_unix_seconds_for_reminder;

/**
 * Global atomic counter ensuring every parallel test gets a unique temporary folder.
 *
 * WHY: `cargo test` runs tests concurrently on multiple threads by default.
 * Combining PID + atomic counter prevents two tests from overwriting each other's files.
 */
static WORKSPACE_COUNTER: AtomicUsize = AtomicUsize::new(1);

/**
 * Isolated temporary directory that automatically cleans itself up when dropped (RAII).
 */
struct TestWorkspace {
    root: PathBuf,
    calendar_file: PathBuf,
    backups_dir: PathBuf,
    log_file: PathBuf,
    drafts_dir: PathBuf,
}

impl TestWorkspace {
    fn new(test_label: &str) -> Self {
        let id = WORKSPACE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let root = env::temp_dir().join(format!("secretaire_test_{}_{}_{}", test_label, pid, id));
        let backups_dir = root.join("backups");
        let drafts_dir = root.join("drafts");

        fs::create_dir_all(&backups_dir).expect("failed to create test backups directory");
        fs::create_dir_all(&drafts_dir).expect("failed to create test drafts directory");

        Self {
            calendar_file: root.join("calendar.ics"),
            log_file: root.join("actions.log"),
            backups_dir,
            drafts_dir,
            root,
        }
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/**
 * Deterministic mock implementation of `TextEngine` for fast offline unit tests.
 *
 * WHY: Records every `(system_prompt, user_prompt)` sent to the LLM so tests can prove
 * exact prompt ordering (such as F5 -> F6) without loading a 2.6 GB model file.
 */
struct MockEngine {
    scripted_replies: Vec<String>,
    recorded_calls: Vec<(String, String)>,
}

impl MockEngine {
    fn with_replies(replies: Vec<&str>) -> Self {
        let mut owned: Vec<String> = Vec::with_capacity(replies.len());
        for reply in replies {
            owned.push(reply.to_string());
        }
        Self {
            scripted_replies: owned,
            recorded_calls: Vec::new(),
        }
    }
}

impl TextEngine for MockEngine {
    fn generate(
        &mut self,
        system_prompt: &str,
        user_prompt: &str,
        _max_tokens: usize,
    ) -> Result<String, String> {
        let call_index = self.recorded_calls.len();
        self.recorded_calls
            .push((system_prompt.to_string(), user_prompt.to_string()));

        match self.scripted_replies.get(call_index) {
            Some(reply) => Ok(reply.clone()),
            None => Err("MockEngine received more calls than scripted replies.".to_string()),
        }
    }
}

/**
 * Builds a valid sample event for reuse across C7 calendar tests.
 */
fn sample_event(uid: &str, title: &str) -> CalendarItem {
    CalendarItem {
        uid: uid.to_string(),
        kind: ItemKind::Event,
        title: title.to_string(),
        date: "2026-12-15".to_string(),
        time: "14:30".to_string(),
        timezone: "+01:00".to_string(),
        duration_minutes: 45,
        reminder_minutes_before: Some(15),
    }
}

/**
 * Counts how many backup files currently exist in `dir`.
 *
 * WHY: Uses a `for` loop strictly because we must traverse ALL directory entries.
 */
fn count_files_in_dir(dir: &Path) -> usize {
    let mut count: usize = 0;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                count += 1;
            }
        }
    }
    count
}

/**
 * C7 TEST (1) + (5): Answering "no" MUST leave `calendar.ics` byte-for-byte unchanged,
 * create no backup, and record the refusal in `actions.log`.
 */
#[test]
fn test_c7_answer_no_leaves_calendar_unchanged_and_logs() {
    let ws = TestWorkspace::new("c7_no");
    let initial_item = sample_event("initial-1@local", "Reunion initiale");
    let initial_ics = serialize_ics(&[initial_item]);
    fs::write(&ws.calendar_file, initial_ics.as_bytes()).expect("write initial calendar");

    let proposed = CalendarWriteAction::Add(sample_event("refused-1@local", "Dentiste"));
    let summary = describe_action_short(&proposed);

    let decision = evaluate_confirmation_input(Some("no"), &summary);
    match decision {
        ConfirmationDecision::Refused { reason } => {
            log_refused_write(&ws.log_file, &summary, &reason).expect("log refusal");
        }
        other => panic!("Expected Refused for 'no', got {:?}", other),
    }

    let after_ics = fs::read_to_string(&ws.calendar_file).expect("read calendar after refusal");
    assert_eq!(
        after_ics, initial_ics,
        "Calendar file must stay unchanged on 'no'"
    );
    assert_eq!(
        count_files_in_dir(&ws.backups_dir),
        0,
        "No backup should be created on refusal"
    );

    let log_content = fs::read_to_string(&ws.log_file).expect("read audit log");
    assert!(
        log_content.contains("WRITE | REFUSED"),
        "Audit log must record REFUSED"
    );
    assert!(
        log_content.contains("Dentiste"),
        "Audit log must mention refused action"
    );
}

/**
 * C7 TEST (2) + (5): Empty input, unknown input, timeout (`None`), and "modify" MUST
 * never produce a `Confirmation` token and MUST leave `calendar.ics` unchanged.
 */
#[test]
fn test_c7_empty_unknown_and_timeout_leave_calendar_unchanged() {
    let ws = TestWorkspace::new("c7_empty_default_no");
    let initial_ics = serialize_ics(&[sample_event("keep-1@local", "Appel client")]);
    fs::write(&ws.calendar_file, initial_ics.as_bytes()).expect("write initial calendar");

    let proposed = CalendarWriteAction::Add(sample_event("blocked-1@local", "Vol Paris"));
    let summary = describe_action_short(&proposed);

    /* Test empty input, whitespace-only input, unknown text, and timeout (None). */
    let refusal_inputs: [Option<&str>; 4] = [Some(""), Some("   \n"), Some("oui-peut-etre"), None];
    for input in refusal_inputs {
        match evaluate_confirmation_input(input, &summary) {
            ConfirmationDecision::Refused { reason } => {
                log_refused_write(&ws.log_file, &summary, &reason).expect("log refusal");
            }
            other => panic!("Input {:?} must default to Refused, got {:?}", input, other),
        }
    }

    /* "modify" must request modification and never return a Confirmation token. */
    match evaluate_confirmation_input(Some("modify"), &summary) {
        ConfirmationDecision::ModifyRequested => {}
        other => panic!("Expected ModifyRequested, got {:?}", other),
    }

    let after_ics = fs::read_to_string(&ws.calendar_file).expect("read calendar");
    assert_eq!(
        after_ics, initial_ics,
        "Calendar must stay unchanged on empty/unknown/timeout"
    );
    assert_eq!(count_files_in_dir(&ws.backups_dir), 0);

    let log_content = fs::read_to_string(&ws.log_file).expect("read audit log");
    let refused_lines = log_content
        .lines()
        .filter(|l| l.contains("WRITE | REFUSED"))
        .count();
    assert_eq!(
        refused_lines, 4,
        "All 4 refused attempts must appear in actions.log"
    );
}

/**
 * C7 TEST (3) + (4) + (5): Answering "yes" writes EXACTLY the announced data in valid
 * RFC 5545 format, creates a backup containing the prior state, and logs the confirmation.
 */
#[test]
fn test_c7_answer_yes_writes_exact_data_creates_backup_and_logs() {
    let ws = TestWorkspace::new("c7_yes");
    let event = sample_event("confirmed-1@local", "Dentiste Centre-Ville");
    let action = CalendarWriteAction::Add(event.clone());
    let summary = describe_action_short(&action);

    /* Verify C7b preview displays every exact field before asking for confirmation. */
    let preview = format_write_preview(&action, &ws.calendar_file);
    assert!(preview.contains("Dentiste Centre-Ville"));
    assert!(preview.contains("2026-12-15"));
    assert!(preview.contains("14:30 (+01:00)"));
    assert!(preview.contains("45 min"));
    assert!(preview.contains("15 minutes avant"));

    let token = match evaluate_confirmation_input(Some("yes"), &summary) {
        ConfirmationDecision::Confirmed(conf) => conf,
        other => panic!("Expected Confirmed for 'yes', got {:?}", other),
    };

    let report = execute_confirmed_write(
        &ws.calendar_file,
        &ws.backups_dir,
        &ws.log_file,
        action,
        token,
    )
    .expect("confirmed write must succeed");

    /* Verify backup exists after write (C7e). */
    assert!(
        report.backup_file.exists(),
        "Backup file must exist after confirmed write"
    );
    assert_eq!(count_files_in_dir(&ws.backups_dir), 1);

    /* Verify RFC 5545 syntax and exact data round-trip. */
    let written_raw = fs::read_to_string(&ws.calendar_file).expect("read written calendar");
    assert!(written_raw.starts_with("BEGIN:VCALENDAR\r\n"));
    assert!(written_raw.contains("VERSION:2.0\r\n"));
    assert!(written_raw.contains("BEGIN:VALARM\r\n"));
    assert!(written_raw.contains("TRIGGER:-PT15M\r\n"));
    assert!(written_raw.ends_with("END:VCALENDAR\r\n"));

    let parsed = parse_ics(&written_raw);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0], event);

    /* Verify audit log contains the confirmed action and backup path (C7g). */
    let log_content = fs::read_to_string(&ws.log_file).expect("read audit log");
    assert!(log_content.contains("WRITE | CONFIRMED"));
    assert!(log_content.contains("Dentiste Centre-Ville"));
    assert!(log_content.contains("backup="));
}

/**
 * C7 TEST (4): Proves that every consecutive write creates a distinct backup and that
 * restoring the backup reverts `calendar.ics` to its exact previous state.
 */
#[test]
fn test_c7_multiple_writes_create_distinct_backups_and_restore_works() {
    let ws = TestWorkspace::new("c7_backups_restore");

    /* First confirmed write: add Event 1. */
    let first = CalendarWriteAction::Add(sample_event("ev-1@local", "Evenement 1"));
    let sum1 = describe_action_short(&first);
    let tok1 = match evaluate_confirmation_input(Some("yes"), &sum1) {
        ConfirmationDecision::Confirmed(c) => c,
        _ => panic!("expected confirmation 1"),
    };
    let report1 = execute_confirmed_write(
        &ws.calendar_file,
        &ws.backups_dir,
        &ws.log_file,
        first,
        tok1,
    )
    .expect("write 1 must succeed");
    let state_after_write_1 = fs::read_to_string(&ws.calendar_file).expect("read state 1");

    /* Second confirmed write: add Event 2. */
    let second = CalendarWriteAction::Add(sample_event("ev-2@local", "Evenement 2"));
    let sum2 = describe_action_short(&second);
    let tok2 = match evaluate_confirmation_input(Some("yes"), &sum2) {
        ConfirmationDecision::Confirmed(c) => c,
        _ => panic!("expected confirmation 2"),
    };
    let report2 = execute_confirmed_write(
        &ws.calendar_file,
        &ws.backups_dir,
        &ws.log_file,
        second,
        tok2,
    )
    .expect("write 2 must succeed");

    assert_ne!(
        report1.backup_file, report2.backup_file,
        "Each write must keep its own backup"
    );
    assert_eq!(count_files_in_dir(&ws.backups_dir), 2);
    assert_eq!(
        parse_ics(&fs::read_to_string(&ws.calendar_file).unwrap()).len(),
        2
    );

    /* Restore backup 2 and prove Event 2 is undone cleanly. */
    fs::copy(&report2.backup_file, &ws.calendar_file).expect("restore backup 2");
    let restored_content = fs::read_to_string(&ws.calendar_file).expect("read restored calendar");
    assert_eq!(restored_content, state_after_write_1);
    assert_eq!(parse_ics(&restored_content).len(), 1);
}

/**
 * C7c + C7g + C7h: Proves calendar reads are logged and ambiguous inputs are rejected.
 */
#[test]
fn test_c7_reads_and_ambiguity_rejection() {
    let ws = TestWorkspace::new("c7_read_ambiguity");
    let action = CalendarWriteAction::Add(sample_event("rd-1@local", "Bilan comptable"));
    let sum = describe_action_short(&action);
    let tok = match evaluate_confirmation_input(Some("yes"), &sum) {
        ConfirmationDecision::Confirmed(c) => c,
        _ => panic!("expected confirmation"),
    };
    execute_confirmed_write(
        &ws.calendar_file,
        &ws.backups_dir,
        &ws.log_file,
        action,
        tok,
    )
    .expect("write must succeed");

    let listed = announce_and_list_items(&ws.calendar_file, &ws.log_file).expect("list succeeds");
    assert_eq!(listed.len(), 1);

    let searched = announce_and_search_items(&ws.calendar_file, &ws.log_file, "comptable")
        .expect("search succeeds");
    assert_eq!(searched.len(), 1);

    let log_content = fs::read_to_string(&ws.log_file).expect("read log");
    let read_entries = log_content
        .lines()
        .filter(|l| l.contains("READ | EXECUTED"))
        .count();
    assert_eq!(read_entries, 2, "Both list and search reads must be logged");

    /* Ambiguous/invalid item (February 30, empty time, empty timezone) must be rejected (C7h). */
    let invalid_item = CalendarItem {
        uid: "bad-1@local".to_string(),
        kind: ItemKind::Event,
        title: "Sans date valide".to_string(),
        date: "2026-02-30".to_string(),
        time: "".to_string(),
        timezone: "".to_string(),
        duration_minutes: 0,
        reminder_minutes_before: None,
    };
    let validation_errors =
        validate_calendar_item(&invalid_item).expect_err("ambiguous/invalid item must be rejected");
    assert_eq!(validation_errors.len(), 4);
}

/**
 * F4 + F5 + F6: Proves text correction works and every summary MUST pass through
 * the two-step F5 (raw summary) -> F6 (rephrase + spell/grammar check) pipeline.
 */
#[test]
fn test_f4_and_f6_mandatory_summary_pipeline() {
    /* Test F4 correction. */
    let mut f4_engine = MockEngine::with_replies(vec!["Bonjour, je confirme notre réunion."]);
    let corrected = correct_text(&mut f4_engine, "Bonjour je confirmé notre reunions.")
        .expect("F4 correction must succeed");
    assert_eq!(corrected, "Bonjour, je confirme notre réunion.");
    assert_eq!(f4_engine.recorded_calls.len(), 1);

    /* Test F5 + F6 mandatory two-stage pipeline. */
    let mut f6_engine = MockEngine::with_replies(vec![
        "Resume brut avec une fote.",
        "Voici un résumé fluide et parfaitement corrigé.",
    ]);

    let verified = summarize_text(&mut f6_engine, "Long compte-rendu de reunion...")
        .expect("F5+F6 summary must succeed");

    assert_eq!(
        f6_engine.recorded_calls.len(),
        2,
        "Pipeline MUST invoke LLM twice (F5 then F6)"
    );
    assert_eq!(
        f6_engine.recorded_calls[0].1,
        "Long compte-rendu de reunion..."
    );
    assert_eq!(
        f6_engine.recorded_calls[1].1, "Resume brut avec une fote.",
        "Stage 2 (F6) MUST receive the raw output of Stage 1 (F5)"
    );
    assert!(f6_engine.recorded_calls[1].0.contains("Reformule"));
    assert_eq!(
        verified.final_text,
        "Voici un résumé fluide et parfaitement corrigé."
    );
}

/**
 * F1 + C6: Validates RFC 5322 `.eml` draft formatting, `X-Unsent: 1` flag, and header
 * injection protection (CR/LF stripped from Subject and To headers).
 */
#[test]
fn test_f1_email_draft_rfc5322_format_and_header_sanitization() {
    let ws = TestWorkspace::new("f1_email");
    let mut engine = MockEngine::with_replies(vec![
        "Bonjour Marie,\n\nPouvons-nous reporter notre réunion à jeudi ?\n\nCordialement.",
    ]);

    let request = EmailDraftRequest {
        recipient: "marie@exemple.fr\r\nBcc: pirate@evil.invalid".to_string(),
        subject: "Report\nInjection".to_string(),
        key_points: "Reporter a jeudi".to_string(),
        tone: "courtois".to_string(),
    };

    let draft = generate_email_draft(&mut engine, &request).expect("draft generation succeeds");
    let saved_path = save_eml_draft(&ws.drafts_dir, &draft).expect("saving .eml succeeds");
    assert!(saved_path.exists());

    let eml = fs::read_to_string(&saved_path).expect("read .eml draft");
    assert!(
        eml.contains("X-Unsent: 1\r\n"),
        "Draft must be marked unsent"
    );
    assert!(eml.contains("MIME-Version: 1.0\r\n"));
    assert!(eml.contains("Content-Type: text/plain; charset=UTF-8\r\n"));
    assert!(
        eml.contains("Subject: Report Injection\r\n"),
        "Newlines in Subject must be neutralized"
    );
    assert!(eml.contains("\r\n\r\nBonjour Marie,\r\n\r\nPouvons-nous"));
    assert!(
        !eml.contains("\r\nBcc:"),
        "Header injection must be prevented"
    );
}

/**
 * F3: Proves local reminders trigger strictly within `[event - minutes_before, event + 15m]`.
 */
#[test]
fn test_f3_due_reminders_trigger_only_in_expected_window() {
    let ws = TestWorkspace::new("f3_reminders");
    let reminder_task = CalendarItem {
        uid: "rem-1@local".to_string(),
        kind: ItemKind::Task,
        title: "Envoyer la declaration".to_string(),
        date: "2026-12-20".to_string(),
        time: "10:00".to_string(),
        timezone: "+01:00".to_string(),
        duration_minutes: 15,
        reminder_minutes_before: Some(15),
    };

    let action = CalendarWriteAction::Add(reminder_task);
    let summary = describe_action_short(&action);
    let token = match evaluate_confirmation_input(Some("yes"), &summary) {
        ConfirmationDecision::Confirmed(c) => c,
        _ => panic!("expected confirmation"),
    };
    execute_confirmed_write(
        &ws.calendar_file,
        &ws.backups_dir,
        &ws.log_file,
        action,
        token,
    )
    .expect("write reminder succeeds");

    let event_epoch =
        to_unix_seconds_for_reminder("2026-12-20", "10:00", "+01:00").expect("valid timestamp");

    /* 20 minutes before: not due yet. */
    let too_early =
        find_due_reminders(&ws.calendar_file, Some(event_epoch - 20 * 60)).expect("check early");
    assert!(too_early.is_empty());

    /* 10 minutes before (within the 15-minute window): MUST trigger. */
    let on_time =
        find_due_reminders(&ws.calendar_file, Some(event_epoch - 10 * 60)).expect("check on time");
    assert_eq!(on_time.len(), 1);
    assert_eq!(on_time[0].item.title, "Envoyer la declaration");

    /* 30 minutes after: expired window, should not trigger anymore. */
    let too_late =
        find_due_reminders(&ws.calendar_file, Some(event_epoch + 30 * 60)).expect("check late");
    assert!(too_late.is_empty());
}
