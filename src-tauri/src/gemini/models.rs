use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GeminiModel {
    Flash25,        // Latest: gemini-2.5-flash
    Flash20,        // Stable: gemini-2.0-flash
    Flash20_8B,     // Free tier: gemini-2.0-flash-8b
    Custom(String), // Custom model endpoint
}

impl GeminiModel {
    pub fn endpoint(&self) -> &str {
        match self {
            Self::Flash25 => "models/gemini-2.5-flash:generateContent",   // Актуальная модель 2.5
            Self::Flash20 => "models/gemini-2.0-flash:generateContent",   // Стабильная модель 2.0
            Self::Flash20_8B => "models/gemini-2.0-flash-8b:generateContent", // Бесплатная модель 2.0 8B
            Self::Custom(endpoint) => endpoint,
        }
    }

    pub fn get_limits(&self) -> ModelLimits {
        match self {
            Self::Flash25 => ModelLimits {
                requests_per_minute: 1000,
                tokens_per_minute: 4_000_000,
                requests_per_day: u32::MAX,
            },
            Self::Flash20 => ModelLimits {
                requests_per_minute: 1000,
                tokens_per_minute: 4_000_000,
                requests_per_day: u32::MAX,
            },
            Self::Flash20_8B => ModelLimits {
                requests_per_minute: 15,
                tokens_per_minute: 1_000_000,
                requests_per_day: 1500,
            },
            Self::Custom(_) => ModelLimits::default(),
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Self::Flash25 => "Gemini 2.5 Flash",
            Self::Flash20 => "Gemini 2.0 Flash",
            Self::Flash20_8B => "Gemini 2.0 Flash 8B",
            Self::Custom(_) => "Custom Model",
        }
    }

    pub fn is_free_tier(&self) -> bool {
        matches!(self, Self::Flash20_8B)
    }
}

impl Default for GeminiModel {
    fn default() -> Self {
        Self::Flash25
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_instruction: Option<Content>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeminiResponse {
    pub candidates: Vec<Candidate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_metadata: Option<UsageMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub content: ResponseContent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safety_ratings: Option<Vec<SafetyRating>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseContent {
    #[serde(default = "model_role")]
    pub role: String,
    pub parts: Vec<ResponsePart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponsePart {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyRating {
    pub category: String,
    pub probability: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_endpoints() {
        assert!(GeminiModel::Flash25.endpoint().contains("gemini-2.5-flash"));
        assert!(GeminiModel::Flash20.endpoint().contains("gemini-2.0-flash:"));
        assert!(GeminiModel::Flash20_8B.endpoint().contains("gemini-2.0-flash-8b"));
        assert_eq!(
            GeminiModel::Custom("models/custom:gen".to_string()).endpoint(),
            "models/custom:gen"
        );
    }

    #[test]
    fn test_model_display_names() {
        assert_eq!(GeminiModel::Flash25.display_name(), "Gemini 2.5 Flash");
        assert_eq!(GeminiModel::Flash20.display_name(), "Gemini 2.0 Flash");
        assert_eq!(GeminiModel::Flash20_8B.display_name(), "Gemini 2.0 Flash 8B");
        assert_eq!(
            GeminiModel::Custom("x".to_string()).display_name(),
            "Custom Model"
        );
    }

    #[test]
    fn test_is_free_tier() {
        assert!(!GeminiModel::Flash25.is_free_tier());
        assert!(!GeminiModel::Flash20.is_free_tier());
        assert!(GeminiModel::Flash20_8B.is_free_tier());
        assert!(!GeminiModel::Custom("x".to_string()).is_free_tier());
    }

    #[test]
    fn test_model_limits() {
        let flash25 = GeminiModel::Flash25.get_limits();
        assert_eq!(flash25.requests_per_minute, 1000);
        assert_eq!(flash25.tokens_per_minute, 4_000_000);

        let free = GeminiModel::Flash20_8B.get_limits();
        assert_eq!(free.requests_per_minute, 15);
        assert_eq!(free.requests_per_day, 1500);

        let custom = GeminiModel::Custom("x".to_string()).get_limits();
        assert_eq!(custom.requests_per_minute, 60); // default
    }

    #[test]
    fn test_default_model() {
        let model = GeminiModel::default();
        assert!(matches!(model, GeminiModel::Flash25));
    }

    #[test]
    fn test_default_model_limits() {
        let limits = ModelLimits::default();
        assert_eq!(limits.requests_per_minute, 60);
        assert_eq!(limits.tokens_per_minute, 1_000_000);
        assert_eq!(limits.requests_per_day, 1000);
    }

    #[test]
    fn test_language_as_str() {
        assert_eq!(Language::Auto.as_str(), "auto");
        assert_eq!(Language::Russian.as_str(), "ru");
        assert_eq!(Language::English.as_str(), "en");
        assert_eq!(Language::Custom("fr".to_string()).as_str(), "fr");
    }

    #[test]
    fn test_default_language() {
        assert!(matches!(Language::default(), Language::Auto));
    }

    #[test]
    fn test_default_output_format() {
        assert!(matches!(OutputFormat::default(), OutputFormat::PlainText));
    }

    #[test]
    fn test_gemini_request_serialization_without_system_instruction() {
        let request = GeminiRequest {
            contents: vec![Content {
                role: "user".to_string(),
                parts: vec![Part::Text {
                    text: "Hello".to_string(),
                }],
            }],
            generation_config: None,
            system_instruction: None,
        };

        let json = serde_json::to_value(&request).unwrap();
        assert!(json.get("contents").is_some());
        assert!(json.get("systemInstruction").is_none());
        assert!(json.get("generationConfig").is_none());
    }

    #[test]
    fn test_gemini_request_serialization_with_system_instruction() {
        let request = GeminiRequest {
            contents: vec![Content {
                role: "user".to_string(),
                parts: vec![Part::Text {
                    text: "Hello".to_string(),
                }],
            }],
            generation_config: None,
            system_instruction: Some(Content {
                role: "user".to_string(),
                parts: vec![Part::Text {
                    text: "You are a transcriptionist.".to_string(),
                }],
            }),
        };

        let json = serde_json::to_value(&request).unwrap();
        assert!(json.get("contents").is_some());
        let sys = json.get("systemInstruction").expect("systemInstruction should be present");
        let parts = sys.get("parts").unwrap().as_array().unwrap();
        assert_eq!(parts[0]["text"], "You are a transcriptionist.");
    }
}
