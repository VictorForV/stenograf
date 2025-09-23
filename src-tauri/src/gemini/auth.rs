use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct GeminiAuth {
    api_key: String,
}

impl GeminiAuth {
    pub fn new(api_key: String) -> Result<Self> {
        if api_key.is_empty() {
            return Err(anyhow!("API key cannot be empty"));
        }

        // Basic validation for Gemini API key format
        if !Self::validate_api_key_format(&api_key) {
            return Err(anyhow!("Invalid API key format"));
        }

        Ok(Self { api_key })
    }

    pub fn get_api_key(&self) -> &str {
        &self.api_key
    }

    pub fn validate_api_key_format(key: &str) -> bool {
        // Gemini API keys are typically 39 characters long and contain alphanumeric characters and dashes
        // This is a basic validation - adjust pattern as needed
        use regex::Regex;
        lazy_static::lazy_static! {
            static ref API_KEY_REGEX: Regex = Regex::new(r"^[A-Za-z0-9\-_]{30,50}$").unwrap();
        }

        API_KEY_REGEX.is_match(key)
    }

    pub async fn test_authentication(&self, base_url: &str) -> Result<bool> {
        use super::models::{Content, GeminiRequest, GenerationConfig, Part};
        use reqwest::Client;

        let client = Client::new();

        // Create a simple test request
        let test_request = GeminiRequest {
            contents: vec![Content {
                role: "user".to_string(),
                parts: vec![Part::Text {
                    text: "Hello".to_string(),
                }],
            }],
            generation_config: Some(GenerationConfig {
                temperature: Some(0.0),
                max_output_tokens: Some(1),
                top_p: None,
                top_k: None,
            }),
        };

        let url = format!(
            "{}/models/gemini-2.0-flash-8b:generateContent?key={}",
            base_url, self.api_key
        );

        let response = client.post(&url).json(&test_request).send().await?;

        // Check if we get a successful response or at least not an auth error
        match response.status().as_u16() {
            200..=299 => Ok(true),
            401 | 403 => Ok(false), // Authentication/authorization failed
            _ => {
                // Other errors might be temporary, so consider auth as potentially valid
                log::warn!(
                    "Unexpected status code during auth test: {}",
                    response.status()
                );
                Ok(true)
            }
        }
    }
}
