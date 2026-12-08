/*!
 * Text processing features:
 * - F4: Spelling and grammar correction.
 * - F5: Text summarization (kept strictly private to enforce F6).
 * - F6: Mandatory pipeline: every summary MUST go through rephrasing +
 *       spelling/grammar correction before being returned to the user.
 */

use crate::llm::TextEngine;

/**
 * Private wrapper representing an unverified draft summary produced by F5.
 *
 * WHY: Making this struct private guarantees no external module can ever display
 * a raw summary directly without running the mandatory F6 refinement step.
 */
struct RawSummary(String);

/**
 * Result of the mandatory F5 + F6 summary pipeline.
 */
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSummary {
    pub final_text: String,
    pub pipeline_steps_executed: [&'static str; 2],
}

/**
 * F4: Corrects spelling and grammar of a French text without altering its meaning.
 */
pub fn correct_text(engine: &mut dyn TextEngine, original_text: &str) -> Result<String, String> {
    let trimmed = original_text.trim();
    if trimmed.is_empty() {
        return Err("Le texte a corriger est vide.".to_string());
    }

    let system_prompt = "Tu es un correcteur orthographique et grammatical francais rigoureux. \
        Corrige uniquement l'orthographe, la grammaire, la conjugaison et la ponctuation du texte fourni. \
        Ne change pas le sens et n'ajoute aucun commentaire. Renvoie uniquement le texte corrige.";

    engine.generate(system_prompt, trimmed, 768)
}

/**
 * F5 (internal stage 1): Produces a raw summary of the input text.
 *
 * WHY THIS IS PRIVATE:
 * Feature F6 requires that EVERY summary go through a rephrasing + spelling/grammar
 * correction pass before being shown to the user.
 */
fn summarize_raw(engine: &mut dyn TextEngine, source_text: &str) -> Result<RawSummary, String> {
    let system_prompt = "Tu es un assistant de synthese en francais. \
        Resume fidelement les idees essentielles du texte suivant de facon concise, \
        sans inventer aucune information absente du texte source.";

    let raw = engine.generate(system_prompt, source_text, 512)?;
    Ok(RawSummary(raw))
}

/**
 * F6 (internal stage 2): Rephrases the raw summary for clarity and corrects its
 * spelling and grammar before final display.
 */
fn rephrase_and_correct_summary(
    engine: &mut dyn TextEngine,
    raw_summary: RawSummary,
) -> Result<String, String> {
    let system_prompt = "Tu es un redacteur et correcteur francais exigeant. \
        Reformule le resume ci-dessous pour le rendre fluide, clair et naturel, \
        puis corrige soigneusement son orthographe et sa grammaire. \
        Ne rajoute aucun fait invente et renvoie uniquement la version finale.";

    engine.generate(system_prompt, &raw_summary.0, 512)
}

/**
 * Public entry point for F5 + F6.
 *
 * WHY: Structurally enforces the two-stage pipeline so a summary can never bypass
 * the mandatory rephrasing and spelling/grammar check.
 */
pub fn summarize_text(
    engine: &mut dyn TextEngine,
    source_text: &str,
) -> Result<VerifiedSummary, String> {
    let trimmed = source_text.trim();
    if trimmed.is_empty() {
        return Err("Le texte a resumer est vide.".to_string());
    }

    let raw = summarize_raw(engine, trimmed)?;
    let polished = rephrase_and_correct_summary(engine, raw)?;

    Ok(VerifiedSummary {
        final_text: polished,
        pipeline_steps_executed: [
            "F5: Resume initial local",
            "F6: Reformulation + correction orthographe/grammaire obligatoire",
        ],
    })
}
