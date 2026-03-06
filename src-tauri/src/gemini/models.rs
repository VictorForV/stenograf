use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GeminiModel {
    Flash25Lite,     // gemini-2.5-flash-lite
    Flash25,         // gemini-2.5-flash (default)
    Pro25,           // gemini-2.5-pro
    Flash31Lite,     // gemini-3.1-flash-lite-preview
    Flash3,          // gemini-3-flash-preview
    Pro31,           // gemini-3.1-pro-preview
    Custom(String),  // User-specified model ID
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPricing {
    /// Cost per 1M input tokens (text)
    pub input_text_per_m: f64,
    /// Cost per 1M input tokens (audio); None means use text rate (approximate)
    pub input_audio_per_m: Option<f64>,
    /// Cost per 1M output tokens
    pub output_per_m: f64,
}

impl ModelPricing {
    pub fn estimate_cost(&self, prompt_tokens: u32, completion_tokens: u32) -> f64 {
        let input_rate = self.input_audio_per_m.unwrap_or(self.input_text_per_m);
        (prompt_tokens as f64 / 1_000_000.0) * input_rate
            + (completion_tokens as f64 / 1_000_000.0) * self.output_per_m
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub estimated_cost_usd: f64,
}

impl GeminiModel {
    pub fn endpoint(&self) -> String {
        let model_id = match self {
            Self::Flash25Lite => "gemini-2.5-flash-lite",
            Self::Flash25 => "gemini-2.5-flash",
            Self::Pro25 => "gemini-2.5-pro",
            Self::Flash31Lite => "gemini-3.1-flash-lite-preview",
            Self::Flash3 => "gemini-3-flash-preview",
            Self::Pro31 => "gemini-3.1-pro-preview",
            Self::Custom(id) => id.as_str(),
        };
        format!("models/{}:generateContent", model_id)
    }

    pub fn display_name(&self) -> &str {
        match self {
            Self::Flash25Lite => "Gemini 2.5 Flash Lite",
            Self::Flash25 => "Gemini 2.5 Flash",
            Self::Pro25 => "Gemini 2.5 Pro",
            Self::Flash31Lite => "Gemini 3.1 Flash Lite (Preview)",
            Self::Flash3 => "Gemini 3 Flash (Preview)",
            Self::Pro31 => "Gemini 3.1 Pro (Preview)",
            Self::Custom(_) => "Custom Model",
        }
    }

    pub fn pricing(&self) -> ModelPricing {
        match self {
            Self::Flash25Lite => ModelPricing {
                input_text_per_m: 0.10,
                input_audio_per_m: Some(0.30),
                output_per_m: 0.40,
            },
            Self::Flash25 => ModelPricing {
                input_text_per_m: 0.30,
                input_audio_per_m: Some(1.00),
                output_per_m: 2.50,
            },
            Self::Pro25 => ModelPricing {
                input_text_per_m: 1.25,
                input_audio_per_m: None,
                output_per_m: 10.00,
            },
            Self::Flash31Lite => ModelPricing {
                input_text_per_m: 0.25,
                input_audio_per_m: Some(0.50),
                output_per_m: 1.50,
            },
            Self::Flash3 => ModelPricing {
                input_text_per_m: 0.50,
                input_audio_per_m: Some(1.00),
                output_per_m: 3.00,
            },
            Self::Pro31 => ModelPricing {
                input_text_per_m: 2.00,
                input_audio_per_m: None,
                output_per_m: 12.00,
            },
            Self::Custom(_) => ModelPricing {
                input_text_per_m: 0.0,
                input_audio_per_m: None,
                output_per_m: 0.0,
            },
        }
    }

    pub fn max_output_tokens(&self) -> u32 {
        match self {
            Self::Custom(_) => 65_536,
            _ => 65_536,
        }
    }

    pub fn is_free_tier(&self) -> bool {
        matches!(
            self,
            Self::Flash25Lite | Self::Flash25 | Self::Pro25 | Self::Flash31Lite | Self::Flash3
        )
    }

    pub fn get_limits(&self) -> ModelLimits {
        match self {
            Self::Custom(_) => ModelLimits::default(),
            Self::Pro25 | Self::Pro31 => ModelLimits {
                requests_per_minute: 150,
                tokens_per_minute: 2_000_000,
                requests_per_day: u32::MAX,
            },
            _ => ModelLimits {
                requests_per_minute: 1000,
                tokens_per_minute: 4_000_000,
                requests_per_day: u32::MAX,
            },
        }
    }

    pub fn from_id(model_id: &str) -> Self {
        // Strip "models/" prefix to avoid double-prefixing in endpoint()
        let model_id = model_id.strip_prefix("models/").unwrap_or(model_id);
        match model_id {
            "gemini-2.5-flash-lite" => Self::Flash25Lite,
            "gemini-2.5-flash" => Self::Flash25,
            "gemini-2.5-pro" => Self::Pro25,
            "gemini-3.1-flash-lite-preview" => Self::Flash31Lite,
            "gemini-3-flash-preview" => Self::Flash3,
            "gemini-3.1-pro-preview" => Self::Pro31,
            // Legacy migrations
            "gemini-2.0-flash" => Self::Flash25,
            "gemini-2.0-flash-8b" | "gemini-2.0-flash-lite" => Self::Flash25Lite,
            "gemini-1.5-flash" => Self::Flash25,
            // Custom
            other => Self::Custom(other.to_string()),
        }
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
        Self::Russian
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
        assert_eq!(
            GeminiModel::Flash25Lite.endpoint(),
            "models/gemini-2.5-flash-lite:generateContent"
        );
        assert_eq!(
            GeminiModel::Flash25.endpoint(),
            "models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            GeminiModel::Pro25.endpoint(),
            "models/gemini-2.5-pro:generateContent"
        );
        assert_eq!(
            GeminiModel::Flash31Lite.endpoint(),
            "models/gemini-3.1-flash-lite-preview:generateContent"
        );
        assert_eq!(
            GeminiModel::Flash3.endpoint(),
            "models/gemini-3-flash-preview:generateContent"
        );
        assert_eq!(
            GeminiModel::Pro31.endpoint(),
            "models/gemini-3.1-pro-preview:generateContent"
        );
    }

    #[test]
    fn test_custom_model_endpoint() {
        assert_eq!(
            GeminiModel::Custom("my-model".into()).endpoint(),
            "models/my-model:generateContent"
        );
    }

    #[test]
    fn test_model_display_names() {
        assert_eq!(GeminiModel::Flash25Lite.display_name(), "Gemini 2.5 Flash Lite");
        assert_eq!(GeminiModel::Flash25.display_name(), "Gemini 2.5 Flash");
        assert_eq!(GeminiModel::Pro25.display_name(), "Gemini 2.5 Pro");
        assert_eq!(
            GeminiModel::Flash31Lite.display_name(),
            "Gemini 3.1 Flash Lite (Preview)"
        );
        assert_eq!(GeminiModel::Flash3.display_name(), "Gemini 3 Flash (Preview)");
        assert_eq!(GeminiModel::Pro31.display_name(), "Gemini 3.1 Pro (Preview)");
        assert_eq!(GeminiModel::Custom("x".into()).display_name(), "Custom Model");
    }

    #[test]
    fn test_is_free_tier() {
        assert!(GeminiModel::Flash25Lite.is_free_tier());
        assert!(GeminiModel::Flash25.is_free_tier());
        assert!(GeminiModel::Pro25.is_free_tier());
        assert!(GeminiModel::Flash31Lite.is_free_tier());
        assert!(GeminiModel::Flash3.is_free_tier());
        assert!(!GeminiModel::Pro31.is_free_tier());
        assert!(!GeminiModel::Custom("x".into()).is_free_tier());
    }

    #[test]
    fn test_model_pricing() {
        let p = GeminiModel::Flash25.pricing();
        assert_eq!(p.input_text_per_m, 0.30);
        assert_eq!(p.input_audio_per_m, Some(1.00));
        assert_eq!(p.output_per_m, 2.50);

        let p = GeminiModel::Pro25.pricing();
        assert!(p.input_audio_per_m.is_none());

        let p = GeminiModel::Custom("x".into()).pricing();
        assert_eq!(p.input_text_per_m, 0.0);
        assert_eq!(p.output_per_m, 0.0);
    }

    #[test]
    fn test_max_output_tokens() {
        assert_eq!(GeminiModel::Flash25.max_output_tokens(), 65_536);
        assert_eq!(GeminiModel::Pro25.max_output_tokens(), 65_536);
        assert_eq!(GeminiModel::Flash31Lite.max_output_tokens(), 65_536);
        assert_eq!(GeminiModel::Custom("x".into()).max_output_tokens(), 65_536);
    }

    #[test]
    fn test_model_limits() {
        let flash = GeminiModel::Flash25.get_limits();
        assert_eq!(flash.requests_per_minute, 1000);
        assert_eq!(flash.tokens_per_minute, 4_000_000);

        let pro = GeminiModel::Pro25.get_limits();
        assert_eq!(pro.requests_per_minute, 150);
        assert_eq!(pro.tokens_per_minute, 2_000_000);

        let custom = GeminiModel::Custom("x".into()).get_limits();
        assert_eq!(custom.requests_per_minute, 60);
    }

    #[test]
    fn test_from_id() {
        assert!(matches!(GeminiModel::from_id("gemini-2.5-flash"), GeminiModel::Flash25));
        assert!(matches!(GeminiModel::from_id("gemini-2.5-flash-lite"), GeminiModel::Flash25Lite));
        assert!(matches!(GeminiModel::from_id("gemini-2.5-pro"), GeminiModel::Pro25));
        assert!(matches!(
            GeminiModel::from_id("gemini-3.1-flash-lite-preview"),
            GeminiModel::Flash31Lite
        ));
        assert!(matches!(
            GeminiModel::from_id("gemini-3-flash-preview"),
            GeminiModel::Flash3
        ));
        assert!(matches!(
            GeminiModel::from_id("gemini-3.1-pro-preview"),
            GeminiModel::Pro31
        ));
        // Legacy migrations
        assert!(matches!(GeminiModel::from_id("gemini-2.0-flash"), GeminiModel::Flash25));
        assert!(matches!(GeminiModel::from_id("gemini-2.0-flash-8b"), GeminiModel::Flash25Lite));
        assert!(matches!(GeminiModel::from_id("gemini-1.5-flash"), GeminiModel::Flash25));
        // Custom
        assert!(matches!(GeminiModel::from_id("unknown-model"), GeminiModel::Custom(_)));
        // models/ prefix stripping
        assert_eq!(GeminiModel::from_id("models/gemini-2.5-flash"), GeminiModel::Flash25);
        assert_eq!(
            GeminiModel::from_id("models/my-custom-model"),
            GeminiModel::Custom("my-custom-model".to_string())
        );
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
        assert!(matches!(Language::default(), Language::Russian));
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
