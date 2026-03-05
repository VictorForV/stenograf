use super::models::*;
use anyhow::{anyhow, Result};
use base64::Engine;
// Rate limiting temporarily disabled for compilation
// use governor::{Quota, RateLimiter};
// use nonzero_ext::*;
use reqwest::Client;
use std::path::Path;
use std::time::Duration;
use tokio::time::sleep;

const GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

#[derive(Debug, Clone)]
pub struct GeminiClient {
    client: Client,
    api_key: String,
    model: GeminiModel,
    base_url: String,
    // rate_limiter: Arc<RateLimiter<String, dashmap::DashMap<String, governor::InMemoryState>, governor::clock::DefaultClock>>,
}

#[derive(Debug, Clone)]
pub struct TranscriptionRequest {
    pub audio_data: Vec<u8>,
    pub mime_type: String,
    pub prompt: String,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub system_instruction: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TranscriptionResponse {
    pub text: String,
    pub timestamps: Vec<Timestamp>,
    pub confidence: f32,
    pub tokens_used: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

impl GeminiClient {
    pub async fn new(api_key: String, model: GeminiModel) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(300)) // 5 minute timeout for large audio files
            .build()?;

        // Rate limiting temporarily disabled for compilation

        Ok(Self {
            client,
            api_key,
            model,
            base_url: GEMINI_BASE_URL.to_string(),
            // rate_limiter,
        })
    }

    pub async fn test_connection(&self) -> Result<bool> {
        let test_request = GeminiRequest {
            contents: vec![Content {
                role: "user".to_string(),
                parts: vec![Part::Text {
                    text: "Test connection".to_string(),
                }],
            }],
            generation_config: Some(GenerationConfig {
                temperature: Some(0.0),
                max_output_tokens: Some(10),
                top_p: None,
                top_k: None,
            }),
            system_instruction: None,
        };

        let url = format!(
            "{}/{}",
            self.base_url,
            self.model.endpoint()
        );

        let response = self.client
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&test_request)
            .send()
            .await?;

        Ok(response.status().is_success())
    }

    #[allow(unused_variables)]
    pub async fn transcribe_audio(
        &self,
        request: TranscriptionRequest,
        chunk_index: usize,
        debug_dir: Option<&Path>,
    ) -> Result<TranscriptionResponse> {
        // Rate limiting temporarily disabled for compilation
        log::info!("Processing transcription request...");

        // Encode audio data to base64
        let audio_base64 = base64::engine::general_purpose::STANDARD.encode(&request.audio_data);

        // Build the request
        let gemini_request = GeminiRequest {
            contents: vec![Content {
                role: "user".to_string(),
                parts: vec![
                    Part::Text {
                        text: request.prompt,
                    },
                    Part::InlineData {
                        inline_data: InlineData {
                            mime_type: request.mime_type,
                            data: audio_base64,
                        },
                    },
                ],
            }],
            generation_config: Some(GenerationConfig {
                temperature: Some(request.temperature),
                max_output_tokens: Some(request.max_output_tokens),
                top_p: None,
                top_k: None,
            }),
            system_instruction: request.system_instruction.map(|text| Content {
                role: "user".to_string(),
                parts: vec![Part::Text { text }],
            }),
        };

        let url = format!(
            "{}/{}",
            self.base_url,
            self.model.endpoint()
        );

        #[cfg(debug_assertions)]
        if let Some(dir) = debug_dir {
            if let Err(e) = super::debug_dump::dump_request(dir, chunk_index, &gemini_request, &url) {
                log::warn!("Failed to dump request for chunk {}: {}", chunk_index, e);
            }
        }

        let response = self.client
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&gemini_request)
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Gemini API error: {}", error_text));
        }

        let gemini_response: GeminiResponse = response.json().await?;

        #[cfg(debug_assertions)]
        if let Some(dir) = debug_dir {
            if let Err(e) = super::debug_dump::dump_response(dir, chunk_index, &gemini_response) {
                log::warn!("Failed to dump response for chunk {}: {}", chunk_index, e);
            }
        }

        self.parse_transcription_response(gemini_response)
    }

    #[allow(unused_variables)]
    pub async fn transcribe_with_retry<F>(
        &self,
        request: TranscriptionRequest,
        max_retries: u32,
        progress_callback: F,
        chunk_index: usize,
        debug_dir: Option<&Path>,
    ) -> Result<TranscriptionResponse>
    where
        F: Fn(f32),
    {
        let mut attempt = 0;
        let mut delay = Duration::from_secs(1);

        loop {
            progress_callback(attempt as f32 / (max_retries + 1) as f32 * 100.0);

            match self.transcribe_audio(request.clone(), chunk_index, debug_dir).await {
                Ok(response) => {
                    progress_callback(100.0);
                    return Ok(response);
                }
                Err(e) if attempt < max_retries => {
                    log::warn!("Transcription attempt {} failed: {}", attempt + 1, e);

                    // Check if it's a rate limit error
                    if e.to_string().contains("rate limit") || e.to_string().contains("429") {
                        delay = Duration::from_secs(60); // Wait 1 minute for rate limits
                    } else {
                        // Exponential backoff for other errors
                        delay = Duration::from_secs_f64(delay.as_secs_f64() * 1.5);
                    }

                    log::info!("Retrying in {:?}...", delay);
                    sleep(delay).await;
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn parse_transcription_response(
        &self,
        response: GeminiResponse,
    ) -> Result<TranscriptionResponse> {
        if response.candidates.is_empty() {
            return Err(anyhow!("No candidates in Gemini response"));
        }

        let candidate = &response.candidates[0];
        if candidate.content.parts.is_empty() {
            return Err(anyhow!("No parts in candidate response"));
        }

        let raw_text = &candidate.content.parts[0].text;

        // Normalize Gemini timestamps (no chunk-duration hint at this stage)
        let text = super::transcription::normalize_gemini_timestamps(raw_text, None);

        // Extract structured timestamps from normalized text
        let timestamps = super::transcription::extract_timestamps_from_text(&text);

        // Calculate basic confidence (placeholder - Gemini doesn't provide this directly)
        let confidence = 0.95;

        // Extract token usage
        let usage = response.usage_metadata.as_ref();
        let prompt_tokens = usage.and_then(|u| u.prompt_token_count).unwrap_or(0);
        let completion_tokens = usage.and_then(|u| u.candidates_token_count).unwrap_or(0);
        let tokens_used = usage.and_then(|u| u.total_token_count).unwrap_or(prompt_tokens + completion_tokens);

        Ok(TranscriptionResponse {
            text,
            timestamps,
            confidence,
            tokens_used,
            prompt_tokens,
            completion_tokens,
        })
    }

    pub fn get_model(&self) -> &GeminiModel {
        &self.model
    }

    pub fn get_rate_limits(&self) -> ModelLimits {
        self.model.get_limits()
    }
}

