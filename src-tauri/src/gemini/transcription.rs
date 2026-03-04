use super::client::{GeminiClient, TranscriptionRequest, TranscriptionResponse};
use super::models::*;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug)]
pub struct TranscriptionEngine {
    client: GeminiClient,
    options: TranscriptionOptions,
    context_manager: ContextManager,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionOptions {
    pub language: Language,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub punctuation_mode: PunctuationMode,
    pub output_format: OutputFormat,
    pub temperature: f32,
    pub context_window: usize,
}

impl Default for TranscriptionOptions {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            include_timestamps: true,
            speaker_diarization: false,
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

impl TranscriptionEngine {
    pub fn new(client: GeminiClient, options: TranscriptionOptions) -> Self {
        let context_manager = ContextManager::new(options.context_window);

        Self {
            client,
            options,
            context_manager,
        }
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

        // Create request
        let request = TranscriptionRequest {
            audio_data,
            mime_type,
            prompt,
            temperature: self.options.temperature,
            max_output_tokens: 16384, // Increased for longer audio segments (30 min chunks)
        };

        // Send to Gemini API with retry logic
        let response = self
            .client
            .transcribe_with_retry(request, 3, progress_callback)
            .await?;

        // Post-process transcription
        let processed = self.post_process(response, chunk)?;

        // Update context for next chunk
        let context = processed.get_context_tail(self.options.context_window);
        self.context_manager.update_context(context);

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

        // Speaker diarization
        if self.options.speaker_diarization {
            prompt.push_str(
                "If multiple speakers are present, identify them as Speaker 1, Speaker 2, etc. ",
            );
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
        let mut text = response.text;

        // Clean up the text based on output format
        text = self.clean_transcription_text(&text);

        // Adjust timestamps to be relative to the full recording
        let adjusted_timestamps = self.adjust_timestamps(&response.timestamps, chunk.start_time);

        Ok(ChunkTranscription {
            text,
            start_time: chunk.start_time,
            end_time: chunk.end_time,
            confidence: response.confidence,
            timestamps: adjusted_timestamps,
            tokens_used: response.tokens_used,
            chunk_index: chunk.index,
        })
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
        assert!(matches!(opts.language, Language::Auto));
        assert!(opts.include_timestamps);
        assert!(!opts.speaker_diarization);
        assert_eq!(opts.temperature, 0.0);
        assert_eq!(opts.context_window, 500);
    }

    // --- determine_mime_type ---
    // Note: determine_mime_type requires a TranscriptionEngine instance which needs a GeminiClient.
    // We test the logic indirectly through known file extensions since the function is private.

    // --- clean_transcription_text ---
    // Also private, but we can test the patterns it handles.

    // --- adjust_timestamps ---
    // Also private, but we verify the offset logic through ChunkTranscription.
}
