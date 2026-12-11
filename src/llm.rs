/*!
 * Local offline language model engine backed by `llama-cpp-2` (v0.1.161).
 *
 * WHY THIS EXISTS:
 * Isolates `llama-cpp-2` behind `TextEngine`, streams generated French words
 * progressively to the terminal for immediate feedback, and caps context/threads
 * for fast CPU responsiveness inside virtual machines.
 */

use std::io::{self, Write};
use std::num::NonZeroU32;
use std::path::Path;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;

/**
 * Maximum context length (prompt + generated answer) in tokens.
 *
 * WHY: Keeps the KV cache around ~0.60 GB for Qwen3-4B (Step 2 RAM budget),
 * guaranteeing total memory usage stays well below the 8 GB ceiling (Constraint C2).
 */
pub const MAX_CONTEXT_TOKENS: u32 = 4096;

/**
 * Abstract text generation contract implemented by the local GGUF engine
 * and by deterministic mock engines during unit tests.
 */
pub trait TextEngine {
    fn generate(
        &mut self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: usize,
    ) -> Result<String, String>;
}

/**
 * Wraps the initialized llama.cpp backend and the loaded GGUF model in memory.
 */
pub struct LlamaEngine {
    backend: LlamaBackend,
    model: LlamaModel,
    thread_count: i32,
}

impl LlamaEngine {
    /**
     * Loads a local GGUF model file from disk completely offline.
     */
    pub fn load(model_path: &Path) -> Result<Self, String> {
        let backend = LlamaBackend::init()
            .map_err(|err| format!("Echec initialisation moteur llama.cpp : {}", err))?;

        let model_params = LlamaModelParams::default();
        let model = LlamaModel::load_from_file(&backend, model_path, &model_params)
            .map_err(|err| {
                format!(
                    "Echec chargement du modele '{}' : {}",
                    model_path.display(),
                    err
                )
            })?;

        /* Cap thread count to avoid CPU cache contention on high-core machines. */
        let detected_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let thread_count = detected_threads.min(8) as i32;

        Ok(Self {
            backend,
            model,
            thread_count,
        })
    }

    /**
     * Formats system and user instructions using the Qwen3 ChatML template.
     *
     * WHY: Closing an empty `<think></think>` block disables hidden reasoning tokens
     * so the first generated token is immediately part of the French answer.
     */
    fn build_chatml_prompt(system_prompt: &str, user_prompt: &str) -> String {
        format!(
            "<|im_start|>system\n{}<|im_end|>\n<|im_start|>user\n{}<|im_end|>\n<|im_start|>assistant\n<think>\n</think>\n",
            system_prompt, user_prompt
        )
    }
}

impl TextEngine for LlamaEngine {
    /**
     * Runs local CPU inference and streams newly decoded French characters progressively.
     *
     * WHY: Strips any trailing Unicode replacement character (`\u{FFFD}`) during partial
     * detokenization so multi-byte French accents (`e`, `a`, `c`) never print garbled glyphs.
     */
    fn generate(
        &mut self,
        system_prompt: &str,
        user_prompt: &str,
        max_tokens: usize,
    ) -> Result<String, String> {
        let vocab = self.model.vocab();
        let prompt = Self::build_chatml_prompt(system_prompt, user_prompt);
        let prompt_tokens: Vec<LlamaToken> = vocab.tokenize(prompt.as_bytes(), true, true);

        let max_prompt_len = (MAX_CONTEXT_TOKENS as usize).saturating_sub(max_tokens + 16);
        if prompt_tokens.len() > max_prompt_len {
            return Err(format!(
                "Texte trop long ({} tokens). Maximum autorise pour respecter la limite 8 Go RAM : {} tokens.",
                prompt_tokens.len(),
                max_prompt_len
            ));
        }

        let ctx_params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(MAX_CONTEXT_TOKENS))
            .with_n_threads(self.thread_count)
            .with_n_threads_batch(self.thread_count);

        let mut context = self
            .model
            .new_context(&self.backend, ctx_params)
            .map_err(|err| format!("Echec creation du contexte memoire : {}", err))?;

        let mut batch = LlamaBatch::new(MAX_CONTEXT_TOKENS as usize, 1);
        let last_prompt_idx = prompt_tokens.len().saturating_sub(1);

        let mut idx: usize = 0;
        let mut batch_error: Option<String> = None;
        while idx < prompt_tokens.len() && batch_error.is_none() {
            let is_last = idx == last_prompt_idx;
            if let Err(err) = batch.add(prompt_tokens[idx], idx as i32, &[0], is_last) {
                batch_error = Some(format!("Erreur ajout token au batch : {}", err));
            }
            idx += 1;
        }
        if let Some(err) = batch_error {
            return Err(err);
        }

        context
            .decode(&mut batch)
            .map_err(|err| format!("Echec evaluation initiale du prompt : {}", err))?;

        let mut sampler = LlamaSampler::chain_simple([
            LlamaSampler::temp(0.2),
            LlamaSampler::top_p(0.9, 1),
            LlamaSampler::dist(42),
        ]);

        let mut generated_tokens: Vec<LlamaToken> = Vec::with_capacity(max_tokens);
        let mut current_pos: i32 = prompt_tokens.len() as i32;
        let mut printed_chars: usize = 0;
        let mut stop_generation = false;
        let mut gen_error: Option<String> = None;

        println!("\n[Generation en cours...]");

        while generated_tokens.len() < max_tokens && !stop_generation && gen_error.is_none() {
            let next_token = sampler.sample(&context, batch.n_tokens() - 1);
            sampler.accept(next_token);

            if vocab.is_eog(next_token) {
                stop_generation = true;
            } else {
                generated_tokens.push(next_token);

                /* Stream newly completed UTF-8 characters every 2 tokens for instant feedback. */
                if generated_tokens.len() % 2 == 0 {
                    let partial_bytes = vocab.detokenize(&generated_tokens, true, false);
                    let partial_lossy = String::from_utf8_lossy(&partial_bytes);
                    let clean_partial = partial_lossy.trim_end_matches('\u{FFFD}');
                    let current_chars = clean_partial.chars().count();
                    if current_chars > printed_chars {
                        let delta: String = clean_partial.chars().skip(printed_chars).collect();
                        print!("{}", delta);
                        let _ = io::stdout().flush();
                        printed_chars = current_chars;
                    }
                }

                batch.clear();
                if let Err(err) = batch.add(next_token, current_pos, &[0], true) {
                    gen_error = Some(format!("Erreur batch generation : {}", err));
                } else if let Err(err) = context.decode(&mut batch) {
                    gen_error = Some(format!("Erreur inference token suivant : {}", err));
                } else {
                    current_pos += 1;
                }
            }
        }

        if let Some(err) = gen_error {
            return Err(err);
        }

        let output_bytes = vocab.detokenize(&generated_tokens, true, false);
        let final_text = String::from_utf8_lossy(&output_bytes);
        let total_chars = final_text.chars().count();
        if total_chars > printed_chars {
            let remaining: String = final_text.chars().skip(printed_chars).collect();
            print!("{}", remaining);
            let _ = io::stdout().flush();
        }
        println!();

        Ok(final_text.trim().to_string())
    }
}