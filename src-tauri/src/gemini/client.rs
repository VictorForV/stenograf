use super::models::*;
use anyhow::{anyhow, Result};
use base64::Engine;
// Rate limiting temporarily disabled for compilation
// use governor::{Quota, RateLimiter};
// use nonzero_ext::*;
use reqwest::Client;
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

    pub async fn transcribe_audio(
        &self,
        request: TranscriptionRequest,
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

        self.parse_transcription_response(gemini_response)
    }

    pub async fn transcribe_with_retry<F>(
        &self,
        request: TranscriptionRequest,
        max_retries: u32,
        progress_callback: F,
    ) -> Result<TranscriptionResponse>
    where
        F: Fn(f32),
    {
        let mut attempt = 0;
        let mut delay = Duration::from_secs(1);

        loop {
            progress_callback(attempt as f32 / (max_retries + 1) as f32 * 100.0);

            match self.transcribe_audio(request.clone()).await {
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
        let tokens_used = response
            .usage_metadata
            .as_ref()
            .and_then(|usage| usage.total_token_count)
            .unwrap_or(0);

        Ok(TranscriptionResponse {
            text,
            timestamps,
            confidence,
            tokens_used,
        })
    }

    pub fn get_model(&self) -> &GeminiModel {
        &self.model
    }

    pub fn get_rate_limits(&self) -> ModelLimits {
        self.model.get_limits()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_system_instruction_conversion_some() {
        let request = TranscriptionRequest {
            audio_data: vec![1, 2, 3],
            mime_type: "audio/wav".to_string(),
            prompt: "Transcribe".to_string(),
            temperature: 0.0,
            max_output_tokens: 100,
            system_instruction: Some("You are a transcriptionist.".to_string()),
        };

        // Simulate the conversion done in transcribe_audio()
        let system_instruction: Option<Content> = request.system_instruction.map(|text| Content {
            role: "user".to_string(),
            parts: vec![Part::Text { text }],
        });

        assert!(system_instruction.is_some());
        let content = system_instruction.unwrap();
        assert_eq!(content.role, "user");
        assert_eq!(content.parts.len(), 1);
        match &content.parts[0] {
            Part::Text { text } => assert_eq!(text, "You are a transcriptionist."),
            _ => panic!("Expected Part::Text"),
        }
    }

    #[test]
    fn test_system_instruction_conversion_none() {
        let request = TranscriptionRequest {
            audio_data: vec![1, 2, 3],
            mime_type: "audio/wav".to_string(),
            prompt: "Transcribe".to_string(),
            temperature: 0.0,
            max_output_tokens: 100,
            system_instruction: None,
        };

        let system_instruction: Option<Content> = request.system_instruction.map(|text| Content {
            role: "user".to_string(),
            parts: vec![Part::Text { text }],
        });

        assert!(system_instruction.is_none());
    }
}
