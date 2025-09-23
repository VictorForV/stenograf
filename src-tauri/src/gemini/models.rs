use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GeminiModel {
    Flash8B,        // Free tier: gemini-2.0-flash-8b
    Flash20,        // Paid: gemini-2.0-flash
    Pro15,          // Paid: gemini-1.5-pro
    Custom(String), // Custom model endpoint
}

impl GeminiModel {
    pub fn endpoint(&self) -> &str {
        match self {
            Self::Flash8B => "models/gemini-1.5-flash:generateContent",  // Исправлено на актуальную модель
            Self::Flash20 => "models/gemini-1.5-pro:generateContent",    // Исправлено на актуальную модель
            Self::Pro15 => "models/gemini-1.5-pro-latest:generateContent", // Исправлено на актуальную модель
            Self::Custom(endpoint) => endpoint,
        }
    }

    pub fn get_limits(&self) -> ModelLimits {
        match self {
            Self::Flash8B => ModelLimits {
                requests_per_minute: 15,
                tokens_per_minute: 1_000_000,
                requests_per_day: 1500,
            },
            Self::Flash20 => ModelLimits {
                requests_per_minute: 1000,
                tokens_per_minute: 4_000_000,
                requests_per_day: u32::MAX,
            },
            Self::Pro15 => ModelLimits {
                requests_per_minute: 360,
                tokens_per_minute: 4_000_000,
                requests_per_day: u32::MAX,
            },
            Self::Custom(_) => ModelLimits::default(),
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Self::Flash8B => "Gemini 1.5 Flash",
            Self::Flash20 => "Gemini 1.5 Pro",
            Self::Pro15 => "Gemini 1.5 Pro Latest",
            Self::Custom(_) => "Custom Model",
        }
    }

    pub fn is_free_tier(&self) -> bool {
        matches!(self, Self::Flash8B)
    }
}

impl Default for GeminiModel {
    fn default() -> Self {
        Self::Flash8B
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelLimits {
    pub requests_per_minute: u32,
    pub tokens_per_minute: u32,
    pub requests_per_day: u32,
}

impl Default for ModelLimits {
    fn default() -> Self {
        Self {
            requests_per_minute: 60,
            tokens_per_minute: 1_000_000,
            requests_per_day: 1000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub free_tier: bool,
    pub limits: ModelLimits,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Timestamp {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiRequest {
    pub contents: Vec<Content>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_config: Option<GenerationConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Content {
    #[serde(default = "default_user_role")]
    pub role: String,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Part {
    Text {
        text: String,
    },
    InlineData {
        #[serde(rename = "inlineData")]
        inline_data: InlineData,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineData {
    pub mime_type: String,
    pub data: String, // base64 encoded
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiResponse {
    pub candidates: Vec<Candidate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_metadata: Option<UsageMetadata>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub content: ResponseContent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safety_ratings: Option<Vec<SafetyRating>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseContent {
    #[serde(default = "model_role")]
    pub role: String,
    pub parts: Vec<ResponsePart>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResponsePart {
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SafetyRating {
    pub category: String,
    pub probability: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_token_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidates_token_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_token_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Language {
    Auto,
    Russian,
    English,
    Custom(String),
}

impl Language {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Auto => "auto",
            Self::Russian => "ru",
            Self::English => "en",
            Self::Custom(lang) => lang,
        }
    }
}

impl Default for Language {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PunctuationMode {
    Auto,
    Standard,
    Enhanced,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum OutputFormat {
    PlainText,
    SRT,
    VTT,
    JSON,
}

impl Default for OutputFormat {
    fn default() -> Self {
        Self::PlainText
    }
}

fn default_user_role() -> String {
    "user".to_string()
}

fn model_role() -> String {
    "model".to_string()
}
