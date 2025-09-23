use super::models::*;
use anyhow::{anyhow, Result};
use base64::Engine;
use bytes::Bytes;
use governor::{DefaultKeyedRateLimiter, Quota, RateLimiter};
use nonzero_ext::*;
use parking_lot::Mutex;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;

const GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

#[derive(Debug, Clone)]
pub struct GeminiClient {
    client: Client,
    api_key: String,
    model: GeminiModel,
    base_url: String,
    rate_limiter: Arc<RateLimiter<String, governor::clock::DefaultClock>>,
}

#[derive(Debug, Clone)]
pub struct TranscriptionRequest {
    pub audio_data: Vec<u8>,
    pub mime_type: String,
    pub prompt: String,
    pub temperature: f32,
    pub max_output_tokens: u32,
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

        // Get rate limits based on model
        let limits = model.get_limits();

        // Create rate limiter based on model limits
        let quota = Quota::per_minute(nonzero!(limits.requests_per_minute));
        let rate_limiter = Arc::new(RateLimiter::keyed(quota));

        Ok(Self {
            client,
            api_key,
            model,
            base_url: GEMINI_BASE_URL.to_string(),
            rate_limiter,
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
        };

        let url = format!(
            "{}/{}?key={}",
            self.base_url,
            self.model.endpoint(),
            self.api_key
        );

        let response = self.client.post(&url).json(&test_request).send().await?;

        Ok(response.status().is_success())
    }

    pub async fn transcribe_audio(
        &self,
        request: TranscriptionRequest,
    ) -> Result<TranscriptionResponse> {
        // Rate limiting using the proper rate limiter
        let key = self.api_key.clone();

        // Wait until we're allowed to make a request
        log::info!("Checking rate limit for API key...");
        match self.rate_limiter.check_key(&key) {
            Ok(_) => {
                log::info!("Rate limit check passed, proceeding with request");
            }
            Err(err) => {
                let wait_time = err.wait_time_from(std::time::Instant::now());
                log::warn!("Rate limit exceeded, waiting {:?}", wait_time);
                tokio::time::sleep(wait_time).await;
                // Check again after waiting
                self.rate_limiter.check_key(&key)?;
            }
        }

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
        };

        let url = format!(
            "{}/{}?key={}",
            self.base_url,
            self.model.endpoint(),
            self.api_key
        );

        let response = self.client.post(&url).json(&gemini_request).send().await?;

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

        let text = &candidate.content.parts[0].text;

        // Parse timestamps if present (basic implementation)
        let timestamps = self.extract_timestamps(text);

        // Calculate basic confidence (placeholder - Gemini doesn't provide this directly)
        let confidence = 0.95; // Assume high confidence for successful responses

        // Extract token usage
        let tokens_used = response
            .usage_metadata
            .as_ref()
            .and_then(|usage| usage.total_token_count)
            .unwrap_or(0);

        Ok(TranscriptionResponse {
            text: text.clone(),
            timestamps,
            confidence,
            tokens_used,
        })
    }

    fn extract_timestamps(&self, text: &str) -> Vec<Timestamp> {
        // Basic timestamp extraction for [HH:MM:SS.mmm] format
        // This is a simplified implementation
        let mut timestamps = Vec::new();
        let lines: Vec<&str> = text.lines().collect();

        for line in lines {
            if let Some(timestamp_match) = self.parse_timestamp_line(line) {
                timestamps.push(timestamp_match);
            }
        }

        timestamps
    }

    fn parse_timestamp_line(&self, line: &str) -> Option<Timestamp> {
        // Look for pattern like [00:01:23.456] Some text here
        use regex::Regex;
        lazy_static::lazy_static! {
            static ref TIMESTAMP_REGEX: Regex = Regex::new(r"\[(\d{2}):(\d{2}):(\d{2})\.(\d{3})\]\s*(.+)").unwrap();
        }

        if let Some(captures) = TIMESTAMP_REGEX.captures(line) {
            let hours: u32 = captures[1].parse().ok()?;
            let minutes: u32 = captures[2].parse().ok()?;
            let seconds: u32 = captures[3].parse().ok()?;
            let milliseconds: u32 = captures[4].parse().ok()?;
            let text = captures[5].to_string();

            let start_time =
                (hours * 3600 + minutes * 60 + seconds) as f64 + milliseconds as f64 / 1000.0;

            Some(Timestamp {
                start: start_time,
                end: start_time + 5.0, // Assume 5 second duration (placeholder)
                text,
            })
        } else {
            None
        }
    }

    pub fn get_model(&self) -> &GeminiModel {
        &self.model
    }

    pub fn get_rate_limits(&self) -> ModelLimits {
        self.model.get_limits()
    }
}

#[cfg(test)]
mod tests;  // Include test module
