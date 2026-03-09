use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    GeminiCloud,
    LocalServer,
}

impl ProviderId {
    pub fn keyring_account(&self) -> &'static str {
        match self {
            ProviderId::GeminiCloud => "gemini_api_key",
            ProviderId::LocalServer => "local_server_api_key",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ProviderId::GeminiCloud => "Gemini Cloud",
            ProviderId::LocalServer => "Local Server",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderHealth {
    pub ok: bool,
    pub provider: ProviderId,
    pub endpoint: Option<String>,
    pub server_version: Option<String>,
    pub account_label: Option<String>,
    pub message: String,
}
