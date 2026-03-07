use super::client::{GeminiClient, TranscriptionRequest, TranscriptionResponse};
use super::models::*;
use anyhow::{anyhow, Result};
use lazy_static::lazy_static;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct TranscriptionEngine {
    client: GeminiClient,
    options: TranscriptionOptions,
    context_manager: ContextManager,
    #[cfg(debug_assertions)]
    debug_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum DiarizationMode {
    Universal,
    Court,
}

impl Default for DiarizationMode {
    fn default() -> Self {
        DiarizationMode::Universal
    }
}

impl DiarizationMode {
    pub fn from_str(s: &str) -> Self {
        match s {
            "court" => DiarizationMode::Court,
            _ => DiarizationMode::Universal,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionOptions {
    pub language: Language,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub diarization_mode: DiarizationMode,
    pub punctuation_mode: PunctuationMode,
    pub output_format: OutputFormat,
    pub temperature: f32,
    pub context_window: usize,
}

impl Default for TranscriptionOptions {
    fn default() -> Self {
        Self {
            language: Language::Russian,
            include_timestamps: true,
            speaker_diarization: false,
            diarization_mode: DiarizationMode::default(),
            punctuation_mode: PunctuationMode::Auto,
            output_format: OutputFormat::PlainText,
            temperature: 0.0,
            context_window: 500, // Number of characters for context
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChunkTranscription {
    pub text: String,
    pub start_time: f64,
    pub end_time: f64,
    pub confidence: f32,
    pub timestamps: Vec<Timestamp>,
    pub tokens_used: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub chunk_index: usize,
}

impl ChunkTranscription {
    pub fn get_context_tail(&self, max_chars: usize) -> String {
        if self.text.len() <= max_chars {
            self.text.clone()
        } else {
            // Get the last max_chars characters, but try to break at word boundaries
            let text = &self.text;
            let start_pos = text.len().saturating_sub(max_chars);

            // Find a safe char boundary near start_pos
            let safe_start = text
                .char_indices()
                .find(|(i, _)| *i >= start_pos)
                .map(|(i, _)| i)
                .unwrap_or(text.len());

            // Find the next space to avoid breaking words
            if safe_start < text.len() {
                if let Some(space_pos) = text[safe_start..].find(' ') {
                    text[safe_start + space_pos..].to_string()
                } else {
                    text[safe_start..].to_string()
                }
            } else {
                text.to_string()
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContextManager {
    previous_context: Option<String>,
    max_context_length: usize,
}

impl ContextManager {
    pub fn new(max_context_length: usize) -> Self {
        Self {
            previous_context: None,
            max_context_length,
        }
    }

    pub fn update_context(&mut self, new_context: String) {
        if new_context.len() > self.max_context_length {
            // Truncate to max length, preferring the end
            let target_start = new_context.len() - self.max_context_length;
            let mut start = target_start;
            while start > 0 && !new_context.is_char_boundary(start) {
                start -= 1;
            }
            self.previous_context = Some(new_context[start..].to_string());
        } else {
            self.previous_context = Some(new_context);
        }
    }

    pub fn get_context(&self) -> Option<&String> {
        self.previous_context.as_ref()
    }

    pub fn clear_context(&mut self) {
        self.previous_context = None;
    }
}

#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub path: std::path::PathBuf,
    pub start_time: f64,
    pub end_time: f64,
    pub duration: f64,
    pub index: usize,
}

// --- Shared timestamp normalization and extraction helpers ---

lazy_static! {
    // Matches [A:B:C] where A, B are digits and C is 1-3 digits (potential Gemini colon-ms)
    static ref GEMINI_COLON_MS_RE: Regex =
        Regex::new(r"\[(\d{1,2}):(\d{2}):(\d{1,3})\]").unwrap();

    // Matches already-canonical [HH:MM:SS.mmm] or [HH:MM:SS,mmm]
    static ref CANONICAL_TS_RE: Regex =
        Regex::new(r"\[\d{2}:\d{2}:\d{2}[.,]\d{3}\]").unwrap();

    // For extraction: [HH:MM:SS.mmm] followed by text
    static ref EXTRACT_TS_RE: Regex =
        Regex::new(r"\[(\d{2}):(\d{2}):(\d{2})\.(\d{3})\]\s*(.+)").unwrap();
}

/// Normalize Gemini's inconsistent timestamp formats to canonical `[HH:MM:SS.mmm]`.
///
/// Uses a two-pass strategy:
/// 1. Detect whether text contains any unambiguous Gemini colon-ms timestamps.
/// 2. Normalize each timestamp using the rule set from the plan.
///
/// `max_expected_seconds`: chunk duration hint for resolving ambiguous `[A:B:CC]` forms.
pub(crate) fn normalize_gemini_timestamps(text: &str, max_expected_seconds: Option<f64>) -> String {
    // Pass 1: detect unambiguous Gemini colon-ms timestamps in the whole text
    let has_unambiguous_gemini = text.lines().any(|line| {
        // Skip lines that already have canonical timestamps
        if CANONICAL_TS_RE.is_match(line) {
            return false;
        }
        if let Some(caps) = GEMINI_COLON_MS_RE.captures(line) {
            let c_str = &caps[3];
            let c_len = c_str.len();
            if c_len == 1 || c_len == 3 {
                return true; // Unambiguous: 1-digit or 3-digit ms
            }
            if c_len == 2 {
                if let Ok(c_val) = c_str.parse::<u32>() {
                    if c_val > 59 {
                        return true; // Unambiguous: 2-digit value > 59
                    }
                }
            }
        }
        false
    });

    // Pass 2: normalize each line
    let mut result_lines: Vec<String> = Vec::new();
    for line in text.lines() {
        // If line already has a canonical timestamp, keep it
        if CANONICAL_TS_RE.is_match(line) {
            result_lines.push(line.to_string());
            continue;
        }

        if let Some(caps) = GEMINI_COLON_MS_RE.captures(line) {
            let a: u32 = caps[1].parse().unwrap_or(0);
            let b: u32 = caps[2].parse().unwrap_or(0);
            let c_str = &caps[3];
            let c_len = c_str.len();
            let c_val: u32 = c_str.parse().unwrap_or(0);

            let is_unambiguous_gemini = c_len == 1 || c_len == 3 || (c_len == 2 && c_val > 59);

            let should_treat_as_gemini = if is_unambiguous_gemini {
                true
            } else if c_len == 2 && c_val <= 59 {
                // Ambiguous: could be HH:MM:SS or MM:SS:ms
                let hh_mm_ss_seconds = (a * 3600 + b * 60 + c_val) as f64;
                let mm_ss_ms_seconds = (a * 60 + b) as f64 + (c_val * 10) as f64 / 1000.0;

                if has_unambiguous_gemini {
                    true
                } else if let Some(max_secs) = max_expected_seconds {
                    hh_mm_ss_seconds > max_secs + 1.0 && mm_ss_ms_seconds <= max_secs + 1.0
                } else {
                    false
                }
            } else {
                false
            };

            if should_treat_as_gemini {
                // Convert MM:SS:ms -> HH:MM:SS.mmm
                let minutes = a;
                let seconds = b;
                let ms = match c_len {
                    1 => c_val * 100, // "0" -> 000, but represented as 0*100=0 -> format as 000
                    2 => c_val * 10,  // "05" -> 050, "60" -> 600
                    3 => c_val,       // "600" -> 600
                    _ => 0,
                };
                let total_seconds = minutes * 60 + seconds;
                let hh = total_seconds / 3600;
                let mm = (total_seconds % 3600) / 60;
                let ss = total_seconds % 60;
                let canonical = format!("[{:02}:{:02}:{:02}.{:03}]", hh, mm, ss, ms);

                // Replace just the timestamp portion in the line
                let match_range = caps.get(0).unwrap();
                let mut new_line = String::new();
                new_line.push_str(&line[..match_range.start()]);
                new_line.push_str(&canonical);
                new_line.push_str(&line[match_range.end()..]);
                result_lines.push(new_line);
            } else {
                result_lines.push(line.to_string());
            }
        } else {
            result_lines.push(line.to_string());
        }
    }

    result_lines.join("\n")
}

/// Extract timestamps from text that has already been normalized to canonical `[HH:MM:SS.mmm]`.
/// Returns `Vec<Timestamp>` with `end = start + 5.0` as placeholder (matching existing behavior).
pub(crate) fn extract_timestamps_from_text(text: &str) -> Vec<Timestamp> {
    let mut timestamps = Vec::new();
    for line in text.lines() {
        if let Some(caps) = EXTRACT_TS_RE.captures(line) {
            let hours: u32 = caps[1].parse().unwrap_or(0);
            let minutes: u32 = caps[2].parse().unwrap_or(0);
            let seconds: u32 = caps[3].parse().unwrap_or(0);
            let milliseconds: u32 = caps[4].parse().unwrap_or(0);
            let text = caps[5].to_string();

            let start =
                (hours * 3600 + minutes * 60 + seconds) as f64 + milliseconds as f64 / 1000.0;

            timestamps.push(Timestamp {
                start,
                end: start + 5.0,
                text,
            });
        }
    }
    timestamps
}

impl TranscriptionEngine {
    pub fn new(client: GeminiClient, options: TranscriptionOptions) -> Self {
        let context_manager = ContextManager::new(options.context_window);

        Self {
            client,
            options,
            context_manager,
            #[cfg(debug_assertions)]
            debug_dir: None,
        }
    }

    #[cfg(debug_assertions)]
    pub fn with_debug_dir(mut self, debug_dir: Option<PathBuf>) -> Self {
        self.debug_dir = debug_dir;
        self
    }

    pub async fn process_chunk(
        &mut self,
        chunk: &AudioChunk,
        progress_callback: impl Fn(f32),
    ) -> Result<ChunkTranscription> {
        // Build contextual prompt
        let prompt = self.build_prompt(chunk, self.context_manager.get_context());

        // Read audio data
        let audio_data = tokio::fs::read(&chunk.path).await?;

        // Determine MIME type based on file extension
        let mime_type = self.determine_mime_type(&chunk.path)?;

        // Build system instruction for diarization
        let system_instruction = self.build_system_instruction();

        // Create request
        let request = TranscriptionRequest {
            audio_data,
            mime_type,
            prompt,
            temperature: self.options.temperature,
            max_output_tokens: self.client.get_model().max_output_tokens(),
            system_instruction,
        };

        // Send to Gemini API with retry logic
        #[cfg(debug_assertions)]
        let debug_dir_ref = self.debug_dir.as_deref();
        #[cfg(not(debug_assertions))]
        let debug_dir_ref: Option<&std::path::Path> = None;

        let response = self
            .client
            .transcribe_with_retry(request, 3, progress_callback, chunk.index, debug_dir_ref)
            .await?;

        // Post-process transcription
        let processed = self.post_process(response, chunk)?;

        // Update context for next chunk, but skip if loop was detected (confidence == 0.0)
        if processed.confidence > 0.0 {
            let context = processed.get_context_tail(self.options.context_window);
            self.context_manager.update_context(context);
        } else {
            log::warn!(
                "Skipping context update for chunk {} due to low confidence (possible loop)",
                chunk.index
            );
            self.context_manager.clear_context();
        }

        Ok(processed)
    }

    fn build_prompt(&self, chunk: &AudioChunk, context: Option<&String>) -> String {
        let mut prompt = String::new();

        // Base instruction
        prompt.push_str("Transcribe the following audio with high accuracy. ");

        // Language specification
        match &self.options.language {
            Language::Auto => prompt.push_str("Detect the language automatically. "),
            Language::Russian => prompt.push_str("The audio is in Russian. "),
            Language::English => prompt.push_str("The audio is in English. "),
            Language::Custom(lang) => prompt.push_str(&format!("The audio is in {}. ", lang)),
        }

        // Timestamp instruction
        if self.options.include_timestamps {
            prompt.push_str("Include timestamps in format [HH:MM:SS.mmm] at the beginning of each sentence or significant pause. ");
        }

        // Speaker diarization with comprehensive instructions
        if self.options.speaker_diarization {
            let is_russian = matches!(self.options.language, Language::Russian | Language::Auto);

            match self.options.diarization_mode {
                DiarizationMode::Court => {
                    if is_russian {
                        prompt.push_str("\n\n# Задача\n\n");
                        prompt.push_str("Точно транскрибировать аудиозапись судебного заседания по репликам участников заседания.\n\n");
                        prompt.push_str("# Идентификация участников\n\n");
                        prompt.push_str(
                            "— Раздели реплики по участникам. Используй обозначения по процессуальному статусу: \
                             Судья, Истец, Ответчик, Представитель истца, Представитель ответчика, Прокурор, Свидетель, Эксперт, Секретарь.\n",
                        );
                        prompt.push_str(
                            "— В случае наличия нескольких лиц с одинаковым статусом добавляй фамилию.\n",
                        );
                        prompt.push_str(
                            "— Обозначения говорящих должны указываться точно, без путаницы.\n",
                        );
                        prompt.push_str(
                            "— Если роль говорящего невозможно определить — используй обозначения «Участник 1», «Участник 2» и т.д.\n",
                        );
                        prompt.push_str(
                            "— Сохраняй одинаковые обозначения участников на протяжении всего сегмента.\n",
                        );
                        prompt.push_str(
                            "— НИКОГДА не пропускай метку говорящего. Каждая реплика ОБЯЗАНА иметь префикс с обозначением участника.\n",
                        );

                        if context.is_some() {
                            prompt.push_str(
                                "— [если есть контекст] В предыдущем сегменте уже были определены участники — \
                                 сохраняй те же обозначения для тех же голосов.\n",
                            );
                        }

                        prompt.push_str("\n# Очистка речи\n\n");
                        prompt.push_str("— Транскрипция должна быть дословной, за исключением следующего:\n");
                        prompt.push_str("  — Удаляй паузы хезитации: «э-э», «м-м», «а-а», «хм» и подобные.\n");
                        prompt.push_str(
                            "  — Удаляй слова-паразиты: эм, ну, вот, как бы, типа, значит, то есть, короче.\n",
                        );
                        prompt.push_str(
                            "  — Удаляй фальстарты и самоисправления — оставляй только исправленную версию.\n",
                        );
                        prompt.push_str("  — Удаляй заикания и повторы слов.\n");
                        prompt.push_str(
                            "— Используй пунктуацию для обозначения естественных пауз вместо слов-паразитов.\n\n",
                        );
                        prompt.push_str("# Формат вывода\n\n");
                        prompt.push_str("[HH:MM:SS.mmm] Роль: текст реплики\n\n");
                        prompt.push_str("Пример:\n");
                        prompt.push_str("[00:00:03.000] Судья: Слушается гражданское дело по иску Иванова к Петрову.\n");
                        prompt.push_str("[00:00:08.500] Представитель истца: Прошу удовлетворить исковые требования в полном объёме.\n");
                        prompt.push_str("[00:00:12.200] Ответчик Петров: Возражаю.\n");
                        prompt.push_str("[00:00:14.800] Ответчик Степанова: Поддерживаю возражение.\n");
                    } else {
                        prompt.push_str("\n\n# Task\n\n");
                        prompt.push_str("Accurately transcribe the audio recording of a court hearing by utterances of the participants.\n\n");
                        prompt.push_str("# Participant Identification\n\n");
                        prompt.push_str(
                            "— Split utterances by participants. Use procedural status designations: \
                             Judge, Plaintiff, Defendant, Plaintiff's Counsel, Defendant's Counsel, Prosecutor, Witness, Expert, Clerk.\n",
                        );
                        prompt.push_str(
                            "— If there are multiple persons with the same status, add the surname.\n",
                        );
                        prompt.push_str(
                            "— Speaker designations must be accurate, without confusion.\n",
                        );
                        prompt.push_str(
                            "— If a speaker's role cannot be determined, use designations \"Participant 1\", \"Participant 2\", etc.\n",
                        );
                        prompt.push_str(
                            "— Keep the same participant designations consistent throughout the segment.\n",
                        );
                        prompt.push_str(
                            "— NEVER omit a speaker label. Every utterance MUST have a participant designation prefix.\n",
                        );

                        if context.is_some() {
                            prompt.push_str(
                                "— [if context exists] Participants were already identified in the previous segment — \
                                 keep the same designations for the same voices.\n",
                            );
                        }

                        prompt.push_str("\n# Speech Cleanup\n\n");
                        prompt.push_str("— The transcription must be verbatim, except for the following:\n");
                        prompt.push_str("  — Remove hesitation pauses: \"uh\", \"um\", \"hmm\" and similar.\n");
                        prompt.push_str(
                            "  — Remove filler words: like, you know, so, basically, actually, I mean, sort of, kind of.\n",
                        );
                        prompt.push_str(
                            "  — Remove false starts and self-corrections — keep only the corrected version.\n",
                        );
                        prompt.push_str("  — Remove stutters and word repetitions.\n");
                        prompt.push_str(
                            "— Use punctuation to indicate natural pauses instead of filler words.\n\n",
                        );
                        prompt.push_str("# Output Format\n\n");
                        prompt.push_str("[HH:MM:SS.mmm] Role: utterance text\n\n");
                        prompt.push_str("Example:\n");
                        prompt.push_str("[00:00:03.000] Judge: The court is hearing the civil case of Ivanov v. Petrov.\n");
                        prompt.push_str("[00:00:08.500] Plaintiff's Counsel: I request that the claims be granted in full.\n");
                        prompt.push_str("[00:00:12.200] Defendant Petrov: I object.\n");
                        prompt.push_str("[00:00:14.800] Defendant Stepanova: I support the objection.\n");
                    }
                }
                DiarizationMode::Universal => {
                    if is_russian {
                        self.build_universal_prompt_ru(&mut prompt, context);
                    } else {
                        self.build_universal_prompt_en(&mut prompt, context);
                    }
                }
            }
        }

        // Punctuation
        match self.options.punctuation_mode {
            PunctuationMode::Auto => prompt.push_str("Use appropriate punctuation. "),
            PunctuationMode::Standard => prompt.push_str("Use standard punctuation only. "),
            PunctuationMode::Enhanced => prompt.push_str(
                "Use enhanced punctuation including em-dashes and proper quotation marks. ",
            ),
        }

        // Context from previous chunk
        if let Some(ctx) = context {
            prompt.push_str(&format!(
                "\n\nContext from previous audio segment (for continuity):\n\"{}...\"\n\n",
                ctx
            ));
        }

        // Chunk timing information
        prompt.push_str(&format!(
            "This audio segment is from {:.1}s to {:.1}s of the full recording. ",
            chunk.start_time, chunk.end_time
        ));

        prompt.push_str(
            "\n\nProvide only the transcription without any additional commentary or explanations.",
        );

        prompt
    }

    fn determine_mime_type(&self, path: &Path) -> Result<String> {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .ok_or_else(|| anyhow!("Unable to determine file extension"))?
            .to_lowercase();

        let mime_type = match extension.as_str() {
            "wav" => "audio/wav",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "aac" => "audio/aac",
            "ogg" => "audio/ogg",
            "flac" => "audio/flac",
            "wma" => "audio/x-ms-wma",
            _ => return Err(anyhow!("Unsupported audio format: {}", extension)),
        };

        Ok(mime_type.to_string())
    }

    fn post_process(
        &self,
        response: TranscriptionResponse,
        chunk: &AudioChunk,
    ) -> Result<ChunkTranscription> {
        // Re-normalize with chunk duration context (resolves remaining ambiguous timestamps)
        let mut text = normalize_gemini_timestamps(&response.text, Some(chunk.duration));

        // Detect and remove hallucination loops
        let (delooped_text, had_loop) = Self::detect_and_remove_loops(&text);
        text = delooped_text;

        // Clean up the text based on output format
        text = self.clean_transcription_text(&text);

        // Re-extract timestamps from the fully normalized and cleaned text
        let extracted_timestamps = extract_timestamps_from_text(&text);

        // Adjust timestamps to be relative to the full recording
        let adjusted_timestamps = self.adjust_timestamps(&extracted_timestamps, chunk.start_time);

        Ok(ChunkTranscription {
            text,
            start_time: chunk.start_time,
            end_time: chunk.end_time,
            confidence: if had_loop { 0.0 } else { response.confidence },
            timestamps: adjusted_timestamps,
            tokens_used: response.tokens_used,
            prompt_tokens: response.prompt_tokens,
            completion_tokens: response.completion_tokens,
            chunk_index: chunk.index,
        })
    }

    /// Detect and truncate repetitive/looping text from Gemini hallucinations.
    /// Returns the cleaned text and whether a loop was detected.
    fn detect_and_remove_loops(text: &str) -> (String, bool) {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() < 6 {
            return (text.to_string(), false);
        }

        // Strategy: find repeated phrases. Check if any short substring repeats
        // excessively within the text (e.g., same phrase 10+ times in a row).
        // We check non-timestamp content to avoid false positives.
        let mut phrase_counts: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        for line in &lines {
            let content = line.trim();
            if content.is_empty() {
                continue;
            }
            // Strip timestamp prefix if present
            let text_part = if content.starts_with('[') {
                content.find(']').map(|i| content[i + 1..].trim()).unwrap_or(content)
            } else {
                content
            };
            // Strip speaker prefix if present
            let text_part = text_part
                .find(": ")
                .map(|i| text_part[i + 2..].trim())
                .unwrap_or(text_part);
            if !text_part.is_empty() {
                *phrase_counts.entry(text_part).or_insert(0) += 1;
            }
        }

        // If any single phrase appears in more than 60% of lines, it's a loop
        let threshold = (lines.len() as f64 * 0.6).ceil() as usize;
        let is_loop = phrase_counts.values().any(|&count| count >= threshold.max(10));

        if is_loop {
            log::warn!(
                "Loop detected in transcription ({} lines). Truncating repeated content.",
                lines.len()
            );
            // Keep only unique consecutive lines (deduplicate runs)
            let mut result_lines: Vec<&str> = Vec::new();
            let mut seen_count = 0usize;
            let mut last_content = "";
            for line in &lines {
                let content = line.trim();
                if content == last_content {
                    seen_count += 1;
                    if seen_count <= 2 {
                        result_lines.push(line);
                    }
                } else {
                    last_content = content;
                    seen_count = 1;
                    result_lines.push(line);
                }
            }
            (result_lines.join("\n"), true)
        } else {
            (text.to_string(), false)
        }
    }

    fn clean_transcription_text(&self, text: &str) -> String {
        let mut cleaned = text.trim().to_string();

        // Remove any introductory text that might have been added by the AI
        let intro_patterns = [
            "Here is the transcription:",
            "Transcription:",
            "The transcription is:",
            "Audio transcription:",
        ];

        for pattern in &intro_patterns {
            if cleaned.starts_with(pattern) {
                cleaned = cleaned[pattern.len()..].trim().to_string();
                break;
            }
        }

        // Remove trailing AI commentary
        let outro_patterns = [
            "\n\nNote:",
            "\n\nPlease note:",
            "\n\n(Note:",
            "\n\nTranscription complete",
        ];

        for pattern in &outro_patterns {
            if let Some(pos) = cleaned.find(pattern) {
                cleaned = cleaned[..pos].trim().to_string();
                break;
            }
        }

        cleaned
    }

    fn adjust_timestamps(&self, timestamps: &[Timestamp], chunk_start_time: f64) -> Vec<Timestamp> {
        timestamps
            .iter()
            .map(|ts| Timestamp {
                start: ts.start + chunk_start_time,
                end: ts.end + chunk_start_time,
                text: ts.text.clone(),
            })
            .collect()
    }

    pub fn get_options(&self) -> &TranscriptionOptions {
        &self.options
    }

    pub fn update_options(&mut self, options: TranscriptionOptions) {
        self.options = options;
        self.context_manager = ContextManager::new(self.options.context_window);
    }

    pub fn reset_context(&mut self) {
        self.context_manager.clear_context();
    }

    fn build_universal_prompt_ru(&self, prompt: &mut String, context: Option<&String>) {
        prompt.push_str("\n\n# Задача\n\n");
        prompt.push_str("Точно транскрибировать аудиозапись по репликам говорящих.\n\n");
        prompt.push_str("# Идентификация говорящих\n\n");
        prompt.push_str(
            "— Раздели реплики по говорящим. По умолчанию используй обозначения: \
             Спикер 1, Спикер 2, Спикер 3 и т.д.\n",
        );
        prompt.push_str(
            "— Если говорящий представился или его явно назвали по имени — используй это имя далее.\n",
        );
        prompt.push_str(
            "— НЕ выдумывай имена и роли говорящих. Используй только те, которые явно прозвучали в аудио.\n",
        );
        prompt.push_str(
            "— Сохраняй одинаковые обозначения говорящих на протяжении всего сегмента.\n",
        );
        prompt.push_str(
            "— НИКОГДА не пропускай метку говорящего. Каждая реплика ОБЯЗАНА иметь префикс с обозначением говорящего.\n",
        );

        if context.is_some() {
            prompt.push_str(
                "— [если есть контекст] В предыдущем сегменте уже были определены говорящие — \
                 сохраняй те же обозначения для тех же голосов.\n",
            );
        }

        prompt.push_str("\n# Очистка речи\n\n");
        prompt.push_str("— Транскрипция должна быть дословной, за исключением следующего:\n");
        prompt.push_str("  — Удаляй паузы хезитации: «э-э», «м-м», «а-а», «хм» и подобные.\n");
        prompt.push_str(
            "  — Удаляй слова-паразиты: эм, ну, вот, как бы, типа, значит, то есть, короче.\n",
        );
        prompt.push_str(
            "  — Удаляй фальстарты и самоисправления — оставляй только исправленную версию.\n",
        );
        prompt.push_str("  — Удаляй заикания и повторы слов.\n");
        prompt.push_str(
            "— Используй пунктуацию для обозначения естественных пауз вместо слов-паразитов.\n\n",
        );
        prompt.push_str("# Формат вывода\n\n");
        prompt.push_str("[HH:MM:SS.mmm] Говорящий: текст реплики\n\n");
        prompt.push_str("Пример:\n");
        prompt.push_str("[00:00:03.000] Спикер 1: Добрый день, начинаем совещание.\n");
        prompt.push_str("[00:00:08.500] Спикер 2: Здравствуйте, у меня вопрос по повестке.\n");
        prompt.push_str("[00:00:12.200] Алексей: Давайте начнём с первого пункта.\n");
    }

    fn build_universal_prompt_en(&self, prompt: &mut String, context: Option<&String>) {
        prompt.push_str("\n\n# Task\n\n");
        prompt.push_str("Accurately transcribe the audio recording by utterances of the speakers.\n\n");
        prompt.push_str("# Speaker Identification\n\n");
        prompt.push_str(
            "— Split utterances by speakers. By default use designations: \
             Speaker 1, Speaker 2, Speaker 3, etc.\n",
        );
        prompt.push_str(
            "— If a speaker introduced themselves or was explicitly called by name, use that name going forward.\n",
        );
        prompt.push_str(
            "— Do NOT invent names or roles for speakers. Only use those explicitly heard in the audio.\n",
        );
        prompt.push_str(
            "— Keep the same speaker designations consistent throughout the segment.\n",
        );
        prompt.push_str(
            "— NEVER omit a speaker label. Every utterance MUST have a speaker designation prefix.\n",
        );

        if context.is_some() {
            prompt.push_str(
                "— [if context exists] Speakers were already identified in the previous segment — \
                 keep the same designations for the same voices.\n",
            );
        }

        prompt.push_str("\n# Speech Cleanup\n\n");
        prompt.push_str("— The transcription must be verbatim, except for the following:\n");
        prompt.push_str("  — Remove hesitation pauses: \"uh\", \"um\", \"hmm\" and similar.\n");
        prompt.push_str(
            "  — Remove filler words: like, you know, so, basically, actually, I mean, sort of, kind of.\n",
        );
        prompt.push_str(
            "  — Remove false starts and self-corrections — keep only the corrected version.\n",
        );
        prompt.push_str("  — Remove stutters and word repetitions.\n");
        prompt.push_str(
            "— Use punctuation to indicate natural pauses instead of filler words.\n\n",
        );
        prompt.push_str("# Output Format\n\n");
        prompt.push_str("[HH:MM:SS.mmm] Speaker: utterance text\n\n");
        prompt.push_str("Example:\n");
        prompt.push_str("[00:00:03.000] Speaker 1: Good afternoon, let's start the meeting.\n");
        prompt.push_str("[00:00:08.500] Speaker 2: Hello, I have a question about the agenda.\n");
        prompt.push_str("[00:00:12.200] Alex: Let's begin with the first item.\n");
    }

    fn build_system_instruction(&self) -> Option<String> {
        if !self.options.speaker_diarization {
            return None;
        }

        let is_russian = matches!(self.options.language, Language::Russian | Language::Auto);

        let instruction = match self.options.diarization_mode {
            DiarizationMode::Court => {
                if is_russian {
                    "Ты — профессиональный судебный секретарь-стенографист."
                } else {
                    "You are a professional court clerk and stenographer."
                }
            }
            DiarizationMode::Universal => {
                if is_russian {
                    "Ты — профессиональный стенографист."
                } else {
                    "You are a professional transcriptionist."
                }
            }
        };

        Some(instruction.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- ContextManager ---
    #[test]
    fn test_context_manager_new() {
        let cm = ContextManager::new(100);
        assert!(cm.get_context().is_none());
    }

    #[test]
    fn test_context_manager_update_and_get() {
        let mut cm = ContextManager::new(100);
        cm.update_context("Hello world".to_string());
        assert_eq!(cm.get_context().unwrap(), "Hello world");
    }

    #[test]
    fn test_context_manager_truncation() {
        let mut cm = ContextManager::new(10);
        let original = "This is a longer string that exceeds the limit";
        cm.update_context(original.to_string());
        let ctx = cm.get_context().unwrap();
        assert!(ctx.len() < original.len(), "Context should be truncated");
        assert!(
            ctx.len() <= 11,
            "Should be near max_context_length (allowing for char boundary)"
        );
    }

    #[test]
    fn test_context_manager_clear() {
        let mut cm = ContextManager::new(100);
        cm.update_context("Something".to_string());
        cm.clear_context();
        assert!(cm.get_context().is_none());
    }

    // --- ChunkTranscription::get_context_tail ---
    #[test]
    fn test_get_context_tail_short_text() {
        let chunk = ChunkTranscription {
            text: "Short".to_string(),
            start_time: 0.0,
            end_time: 5.0,
            confidence: 1.0,
            timestamps: vec![],
            tokens_used: 10,
            prompt_tokens: 0,
            completion_tokens: 0,
            chunk_index: 0,
        };
        assert_eq!(chunk.get_context_tail(100), "Short");
    }

    #[test]
    fn test_get_context_tail_long_text() {
        let chunk = ChunkTranscription {
            text: "The quick brown fox jumps over the lazy dog".to_string(),
            start_time: 0.0,
            end_time: 5.0,
            confidence: 1.0,
            timestamps: vec![],
            tokens_used: 10,
            prompt_tokens: 0,
            completion_tokens: 0,
            chunk_index: 0,
        };
        let original_len = chunk.text.len();
        let tail = chunk.get_context_tail(20);
        assert!(
            tail.len() < original_len,
            "Tail should be shorter than original"
        );
        assert!(tail.len() <= 25, "Tail should be roughly max_chars or less");
        assert!(
            chunk.text.contains(tail.trim()),
            "Tail should be a substring of original"
        );
    }

    // --- TranscriptionOptions default ---
    #[test]
    fn test_transcription_options_default() {
        let opts = TranscriptionOptions::default();
        assert!(matches!(opts.language, Language::Russian));
        assert!(opts.include_timestamps);
        assert!(!opts.speaker_diarization);
        assert_eq!(opts.temperature, 0.0);
        assert_eq!(opts.context_window, 500);
    }

    // --- normalize_gemini_timestamps / extract_timestamps_from_text ---

    #[test]
    fn test_normalize_unambiguous_gemini_3digit() {
        assert_eq!(
            normalize_gemini_timestamps("[01:12:600] Привет", None),
            "[00:01:12.600] Привет"
        );
    }

    #[test]
    fn test_normalize_unambiguous_gemini_1digit() {
        assert_eq!(
            normalize_gemini_timestamps("[01:42:0] Текст", None),
            "[00:01:42.000] Текст"
        );
    }

    #[test]
    fn test_normalize_ambiguous_two_digit_when_response_is_clearly_gemini() {
        let input = "[00:03:300] Первая\n[00:12:00] Вторая";
        let expected = "[00:00:03.300] Первая\n[00:00:12.000] Вторая";
        assert_eq!(normalize_gemini_timestamps(input, None), expected);
    }

    #[test]
    fn test_normalize_ambiguous_two_digit_with_chunk_duration_hint() {
        assert_eq!(
            normalize_gemini_timestamps("[00:12:00] Текст", Some(30.0)),
            "[00:00:12.000] Текст"
        );
    }

    #[test]
    fn test_normalize_ambiguous_two_digit_without_context_preserves_legacy_hh_mm_ss() {
        assert_eq!(
            normalize_gemini_timestamps("[00:00:05] Hello", None),
            "[00:00:05] Hello"
        );
    }

    #[test]
    fn test_extract_timestamps_from_normalized_text() {
        let text = "[00:00:03.300] Первая\n[00:00:12.000] Вторая";
        let timestamps = extract_timestamps_from_text(text);
        assert_eq!(timestamps.len(), 2);
        assert!((timestamps[0].start - 3.3).abs() < 0.001);
        assert_eq!(timestamps[0].text, "Первая");
        assert!((timestamps[1].start - 12.0).abs() < 0.001);
        assert_eq!(timestamps[1].text, "Вторая");
    }

    #[test]
    fn test_normalize_preserves_non_timestamp_brackets() {
        assert_eq!(
            normalize_gemini_timestamps("[01:12:600] Он сказал [что-то] важное", None),
            "[00:01:12.600] Он сказал [что-то] важное"
        );
    }

    // --- Helper for TranscriptionEngine tests ---

    fn make_engine(speaker_diarization: bool) -> TranscriptionEngine {
        make_engine_with_language(speaker_diarization, Language::Auto)
    }

    fn make_engine_with_language(
        speaker_diarization: bool,
        language: Language,
    ) -> TranscriptionEngine {
        // GeminiClient::new is async; we construct one using a runtime just for testing
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = rt
            .block_on(GeminiClient::new(
                "test-key".to_string(),
                GeminiModel::Flash25,
            ))
            .unwrap();
        let options = TranscriptionOptions {
            speaker_diarization,
            language,
            ..Default::default()
        };
        TranscriptionEngine::new(client, options)
    }

    fn make_engine_with_mode(
        speaker_diarization: bool,
        language: Language,
        diarization_mode: DiarizationMode,
    ) -> TranscriptionEngine {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = rt
            .block_on(GeminiClient::new(
                "test-key".to_string(),
                GeminiModel::Flash25,
            ))
            .unwrap();
        let options = TranscriptionOptions {
            speaker_diarization,
            language,
            diarization_mode,
            ..Default::default()
        };
        TranscriptionEngine::new(client, options)
    }

    fn make_chunk(start: f64, end: f64) -> AudioChunk {
        AudioChunk {
            path: std::path::PathBuf::from("/tmp/test.wav"),
            start_time: start,
            end_time: end,
            duration: end - start,
            index: 0,
        }
    }

    // --- build_system_instruction ---

    #[test]
    fn test_build_system_instruction_diarization_on_auto() {
        let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Court);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("судебный"));
        assert!(text.contains("стенографист"));
    }

    #[test]
    fn test_build_system_instruction_diarization_on_russian() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Court);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("стенографист"));
        assert!(text.contains("судебный"));
    }

    #[test]
    fn test_build_system_instruction_diarization_off() {
        let engine = make_engine(false);
        assert!(engine.build_system_instruction().is_none());
    }

    // --- build_prompt with diarization ---

    #[test]
    fn test_build_prompt_diarization_on_auto_includes_russian_universal_instructions() {
        let engine = make_engine(true);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(prompt.contains("Идентификация говорящих"));
        assert!(prompt.contains("Спикер 1"));
        assert!(!prompt.contains("Судья"));
        assert!(!prompt.contains("court hearing"));
    }

    #[test]
    fn test_build_prompt_diarization_on_russian_includes_russian_speaker_instructions() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Court);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(prompt.contains("Идентификация участников"));
        assert!(prompt.contains("Участник 1"));
        assert!(prompt.contains("Судья"));
        assert!(prompt.contains("судебного заседания"));
        assert!(prompt.contains("НИКОГДА не пропускай метку говорящего"));
    }

    #[test]
    fn test_build_prompt_diarization_on_auto_includes_russian_filler_removal() {
        let engine = make_engine(true);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(prompt.contains("Очистка речи"));
        assert!(prompt.contains("слова-паразиты"));
        assert!(prompt.contains("фальстарты"));
        assert!(prompt.contains("заикания"));
    }

    #[test]
    fn test_build_prompt_diarization_on_russian_includes_russian_filler_removal() {
        let engine = make_engine_with_language(true, Language::Russian);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(prompt.contains("Очистка речи"));
        assert!(prompt.contains("слова-паразиты"));
        assert!(prompt.contains("эм"));
        assert!(prompt.contains("фальстарты"));
        assert!(prompt.contains("заикания"));
    }

    #[test]
    fn test_build_prompt_diarization_off_no_speaker_instructions() {
        let engine = make_engine(false);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(!prompt.contains("Participant Identification"));
        assert!(!prompt.contains("Идентификация участников"));
        assert!(!prompt.contains("Speech Cleanup"));
        assert!(!prompt.contains("Очистка речи"));
    }

    #[test]
    fn test_build_prompt_diarization_with_context_includes_continuity_auto() {
        let engine = make_engine(true);
        let chunk = make_chunk(30.0, 60.0);
        let context = "Спикер 1: Привет, как дела?".to_string();
        let prompt = engine.build_prompt(&chunk, Some(&context));

        assert!(prompt.contains("предыдущем сегменте"));
        assert!(prompt.contains("те же обозначения"));
    }

    #[test]
    fn test_build_prompt_diarization_with_context_includes_continuity_russian() {
        let engine = make_engine_with_language(true, Language::Russian);
        let chunk = make_chunk(30.0, 60.0);
        let context = "Спикер 1: Привет, как дела?".to_string();
        let prompt = engine.build_prompt(&chunk, Some(&context));

        assert!(prompt.contains("предыдущем сегменте"));
        assert!(prompt.contains("те же обозначения"));
    }

    #[test]
    fn test_build_prompt_diarization_without_context_no_continuity() {
        let engine = make_engine(true);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(!prompt.contains("previous segment"));
        assert!(!prompt.contains("предыдущем сегменте"));
    }

    #[test]
    fn test_build_prompt_diarization_off_with_context_no_speaker_continuity() {
        let engine = make_engine(false);
        let chunk = make_chunk(30.0, 60.0);
        let context = "Some previous text".to_string();
        let prompt = engine.build_prompt(&chunk, Some(&context));

        assert!(!prompt.contains("previous segment"));
        assert!(!prompt.contains("предыдущем сегменте"));
        assert!(!prompt.contains("Participant Identification"));
        assert!(!prompt.contains("Идентификация участников"));
        // Context itself should still be included for general continuity
        assert!(prompt.contains("Some previous text"));
    }

    #[test]
    fn test_build_prompt_diarization_english_uses_english_instructions() {
        let engine = make_engine_with_mode(true, Language::English, DiarizationMode::Court);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);

        assert!(prompt.contains("Participant Identification"));
        assert!(!prompt.contains("Идентификация участников"));
    }

    // --- Universal mode tests ---

    #[test]
    fn test_build_prompt_universal_russian() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Universal);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);
        assert!(prompt.contains("Идентификация говорящих"));
        assert!(prompt.contains("Спикер 1"));
        assert!(!prompt.contains("Судья"));
        assert!(!prompt.contains("судебного заседания"));
        assert!(prompt.contains("Очистка речи"));
        assert!(prompt.contains("НИКОГДА не пропускай метку говорящего"));
        assert!(prompt.contains("представился"));
        assert!(prompt.contains("НЕ выдумывай"));
    }

    #[test]
    fn test_build_prompt_universal_english() {
        let engine = make_engine_with_mode(true, Language::English, DiarizationMode::Universal);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);
        assert!(prompt.contains("Speaker Identification"));
        assert!(prompt.contains("Speaker 1"));
        assert!(!prompt.contains("Judge"));
        assert!(!prompt.contains("court hearing"));
        assert!(prompt.contains("Speech Cleanup"));
        assert!(prompt.contains("NEVER omit a speaker label"));
        assert!(prompt.contains("introduced themselves"));
        assert!(prompt.contains("Do NOT invent"));
    }

    #[test]
    fn test_build_prompt_universal_auto_uses_russian() {
        let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Universal);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);
        assert!(prompt.contains("Идентификация говорящих"));
        assert!(prompt.contains("Спикер 1"));
        assert!(!prompt.contains("Speaker Identification"));
    }

    #[test]
    fn test_build_prompt_court_russian_unchanged() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Court);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);
        assert!(prompt.contains("судебного заседания"));
        assert!(prompt.contains("Судья"));
        assert!(prompt.contains("Идентификация участников"));
    }

    #[test]
    fn test_build_prompt_court_auto_uses_russian() {
        let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Court);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);
        assert!(prompt.contains("судебного заседания"));
        assert!(prompt.contains("Судья"));
    }

    #[test]
    fn test_build_prompt_diarization_off_ignores_mode() {
        let engine = make_engine_with_mode(false, Language::Russian, DiarizationMode::Court);
        let chunk = make_chunk(0.0, 30.0);
        let prompt = engine.build_prompt(&chunk, None);
        assert!(!prompt.contains("судебного заседания"));
        assert!(!prompt.contains("Идентификация"));
    }

    #[test]
    fn test_build_prompt_universal_with_context_continuity() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Universal);
        let chunk = make_chunk(30.0, 60.0);
        let context = "Спикер 1: Привет".to_string();
        let prompt = engine.build_prompt(&chunk, Some(&context));
        assert!(prompt.contains("предыдущем сегменте"));
        assert!(prompt.contains("те же обозначения"));
    }

    #[test]
    fn test_system_instruction_universal_russian() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Universal);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("стенографист"));
        assert!(!text.contains("судебный"));
    }

    #[test]
    fn test_system_instruction_universal_english() {
        let engine = make_engine_with_mode(true, Language::English, DiarizationMode::Universal);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("transcriptionist"));
        assert!(!text.contains("court"));
    }

    #[test]
    fn test_system_instruction_universal_auto_uses_russian() {
        let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Universal);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("стенографист"));
    }

    #[test]
    fn test_system_instruction_court_russian() {
        let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Court);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("судебный"));
        assert!(text.contains("стенографист"));
    }

    #[test]
    fn test_system_instruction_court_auto_uses_russian() {
        let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Court);
        let instruction = engine.build_system_instruction();
        assert!(instruction.is_some());
        let text = instruction.unwrap();
        assert!(text.contains("судебный"));
    }
}
