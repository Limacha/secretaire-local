/*!
 * F1: Local e-mail drafting (NEVER sends e-mails, Constraint C6).
 *
 * Standard used:
 * IETF RFC 5322 (Internet Message Format) for portable `.eml` draft files.
 * No networking module (`std::net`) is imported anywhere in this project.
 */

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::llm::TextEngine;
use crate::time_util::{current_utc_datetime, format_filename_stamp, format_rfc5322_utc};

/**
 * User specifications needed to draft an e-mail locally.
 */
#[derive(Debug, Clone)]
pub struct EmailDraftRequest {
    pub recipient: String,
    pub subject: String,
    pub key_points: String,
    pub tone: String,
}

/**
 * Generated e-mail draft ready to copy or save as a local `.eml` file.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailDraft {
    pub recipient: String,
    pub subject: String,
    pub body: String,
    pub date_rfc5322: String,
}

/**
 * Removes CR/LF characters from header values to guarantee valid RFC 5322 syntax.
 *
 * WHY: Raw newlines inside `To:` or `Subject:` would split the header section
 * and corrupt the `.eml` file when opened in a mail client.
 */
fn sanitize_header_value(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ").trim().to_string()
}

/**
 * Produces a safe ASCII slug from the subject for readable draft filenames.
 */
fn sanitize_filename_slug(subject: &str) -> String {
    let mut slug = String::with_capacity(32);
    let bytes = subject.as_bytes();
    let mut index: usize = 0;

    while index < bytes.len() && slug.len() < 32 {
        let ch = bytes[index];
        if ch.is_ascii_alphanumeric() {
            slug.push((ch as char).to_ascii_lowercase());
        } else if ch == b' ' || ch == b'-' || ch == b'_' {
            if !slug.ends_with('_') && !slug.is_empty() {
                slug.push('_');
            }
        }
        index += 1;
    }

    if slug.is_empty() {
        "brouillon".to_string()
    } else {
        slug.trim_end_matches('_').to_string()
    }
}

/**
 * Generates an e-mail draft body using the local LLM.
 */
pub fn generate_email_draft(
    engine: &mut dyn TextEngine,
    request: &EmailDraftRequest,
) -> Result<EmailDraft, String> {
    let recipient = sanitize_header_value(&request.recipient);
    let subject = sanitize_header_value(&request.subject);
    let key_points = request.key_points.trim();

    if subject.is_empty() || key_points.is_empty() {
        return Err("L'objet et les points cles de l'e-mail sont obligatoires.".to_string());
    }

    let tone = if request.tone.trim().is_empty() {
        "professionnel et courtois"
    } else {
        request.tone.trim()
    };

    let system_prompt = "Tu es un secretaire francophone professionnel. \
        Redige uniquement le corps d'un e-mail en francais (salutation, message clair, formule de politesse). \
        N'invente aucune information factuelle absente des consignes. N'ecris pas la ligne Objet.";

    let user_prompt = format!(
        "Destinataire : {}\nObjet : {}\nTon souhaite : {}\nPoints a inclure :\n{}",
        if recipient.is_empty() {
            "(non precise)"
        } else {
            &recipient
        },
        subject,
        tone,
        key_points
    );

    let body = engine.generate(system_prompt, &user_prompt, 768)?;
    let now = current_utc_datetime();

    Ok(EmailDraft {
        recipient,
        subject,
        body,
        date_rfc5322: format_rfc5322_utc(&now),
    })
}

/**
 * Formats an `EmailDraft` into a standard RFC 5322 `.eml` text document using CRLF line endings.
 *
 * WHY: `X-Unsent: 1` tells desktop mail clients (Thunderbird, Apple Mail, Outlook)
 * to open the file as an editable draft rather than a received message.
 */
pub fn format_eml(draft: &EmailDraft) -> String {
    let normalized_body = draft.body.replace("\r\n", "\n").replace('\n', "\r\n");
    let to_header = if draft.recipient.is_empty() {
        "destinataire@exemple.local".to_string()
    } else {
        sanitize_header_value(&draft.recipient)
    };

    format!(
        "Date: {}\r\n\
         From: brouillon-local@localhost\r\n\
         To: {}\r\n\
         Subject: {}\r\n\
         X-Unsent: 1\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=UTF-8\r\n\
         Content-Transfer-Encoding: 8bit\r\n\
         \r\n\
         {}\r\n",
        draft.date_rfc5322,
        to_header,
        sanitize_header_value(&draft.subject),
        normalized_body
    )
}

/**
 * Saves an `.eml` draft locally inside `drafts_dir` without ever sending it.
 */
pub fn save_eml_draft(drafts_dir: &Path, draft: &EmailDraft) -> io::Result<PathBuf> {
    fs::create_dir_all(drafts_dir)?;
    let stamp = format_filename_stamp(&current_utc_datetime());
    let slug = sanitize_filename_slug(&draft.subject);

    let mut suffix: u32 = 0;
    let mut candidate = drafts_dir.join(format!("draft_{}_{}.eml", stamp, slug));
    while candidate.exists() {
        suffix += 1;
        candidate = drafts_dir.join(format!("draft_{}_{}_{}.eml", stamp, slug, suffix));
    }

    let content = format_eml(draft);
    fs::write(&candidate, content.as_bytes())?;
    Ok(candidate)
}
