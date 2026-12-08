/*!
 * C7f Confirmation Gate: enforces explicit human approval in Rust's type system.
 *
 * DESIGN EXPLANATION:
 * `Confirmation` holds a private zero-sized field (`_private: ()`) and does NOT
 * implement `Clone` or `Copy`. Therefore:
 * 1. No module outside `confirmation.rs` can ever construct a `Confirmation`.
 * 2. Only an explicit `"yes"` answer inside `evaluate_confirmation_input` produces one.
 * 3. Passing `Confirmation` by value to `calendar::execute_confirmed_write` consumes it,
 *    preventing accidental reuse for a second write.
 */

use std::io::{self, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/**
 * Default timeout before an unanswered confirmation prompt automatically defaults to NO (C7b).
 */
pub const DEFAULT_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(60);

/**
 * Single-use proof that the user explicitly typed "yes" for a specific write action.
 */
#[derive(Debug)]
pub struct Confirmation {
    _private: (),
    action_summary: String,
}

impl Confirmation {
    /**
     * Returns the human-readable summary associated with this confirmed action.
     */
    pub fn action_summary(&self) -> &str {
        &self.action_summary
    }
}

/**
 * Outcome of the C7 confirmation gate.
 */
#[derive(Debug)]
pub enum ConfirmationDecision {
    Confirmed(Confirmation),
    Refused { reason: String },
    ModifyRequested,
}

/**
 * Pure decision function enforcing C7b:
 * - "yes" -> Confirmed(Confirmation)
 * - "modify" -> ModifyRequested
 * - "no", empty input, unknown input, or timeout (`None`) -> Refused (default = NO)
 *
 * WHY THIS IS A PURE FUNCTION:
 * Separating input evaluation from terminal I/O allows unit tests (Step 6) to prove
 * every C7 branch deterministically without fragile stdin redirection.
 */
pub fn evaluate_confirmation_input(
    raw_input: Option<&str>,
    action_summary: &str,
) -> ConfirmationDecision {
    match raw_input {
        None => ConfirmationDecision::Refused {
            reason: "delai depasse ou entree fermee (defaut = no)".to_string(),
        },
        Some(text) => {
            let normalized = text.trim().to_ascii_lowercase();
            if normalized == "yes" {
                ConfirmationDecision::Confirmed(Confirmation {
                    _private: (),
                    action_summary: action_summary.to_string(),
                })
            } else if normalized == "modify" {
                ConfirmationDecision::ModifyRequested
            } else if normalized == "no" {
                ConfirmationDecision::Refused {
                    reason: "refus explicite par l'utilisateur (no)".to_string(),
                }
            } else if normalized.is_empty() {
                ConfirmationDecision::Refused {
                    reason: "entree vide (defaut = no)".to_string(),
                }
            } else {
                ConfirmationDecision::Refused {
                    reason: format!("reponse inconnue '{}' (defaut = no)", text.trim()),
                }
            }
        }
    }
}

/**
 * Displays the plain-language announcement (C7a) and exact write data (C7b),
 * then waits for user input up to `timeout` using only `std::thread` and `std::sync::mpsc`.
 *
 * KNOWN STD LIMITATION:
 * Rust's standard `stdin().read_line()` is blocking; if a timeout triggers, this function
 * immediately returns `Refused` safely (writing nothing), while the background reader
 * thread exits as soon as the terminal closes or receives a newline.
 */
pub fn request_confirmation(
    plain_announcement: &str,
    exact_data_preview: &str,
    action_summary: &str,
    timeout: Duration,
) -> ConfirmationDecision {
    println!("\n================ CONFIRMATION CALENDRIER (C7) ================");
    println!("Action prevue : {}", plain_announcement);
    println!("{}", exact_data_preview);
    println!("==============================================================");
    print!(
        "Confirmez-vous cette ecriture ? [yes / no / modify] (defaut = no, delai {}s) : ",
        timeout.as_secs()
    );
    let _ = io::stdout().flush();

    let (sender, receiver) = mpsc::channel::<Option<String>>();
    thread::spawn(move || {
        let mut buffer = String::new();
        let read_result = io::stdin().read_line(&mut buffer);
        let payload = match read_result {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(buffer),
        };
        let _ = sender.send(payload);
    });

    let maybe_input = match receiver.recv_timeout(timeout) {
        Ok(Some(line)) => Some(line),
        Ok(None) | Err(_) => {
            println!("\n[DELAI DEPASSE] Aucune confirmation recue : action annulee (defaut = no).");
            None
        }
    };

    evaluate_confirmation_input(maybe_input.as_deref(), action_summary)
}
