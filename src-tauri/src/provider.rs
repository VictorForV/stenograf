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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_ids_have_distinct_keyring_accounts() {
        let gemini = ProviderId::GeminiCloud.keyring_account();
        let local = ProviderId::LocalServer.keyring_account();
        assert_ne!(gemini, local);
        assert_eq!(gemini, "gemini_api_key");
        assert_eq!(local, "local_server_api_key");
    }

    #[test]
    fn local_client_normalizes_trailing_slash() {
        let client = crate::local_server::LocalServerClient::new(
            "http://127.0.0.1:3470/", "test_key"
        );
        assert!(!client.base_url().ends_with('/'));
    }

    #[test]
    fn local_client_preserves_clean_url() {
        let client = crate::local_server::LocalServerClient::new(
            "http://127.0.0.1:3470", "test_key"
        );
        assert_eq!(client.base_url(), "http://127.0.0.1:3470");
    }

    #[test]
    fn gemini_key_validation_rejects_local_format() {
        let storage = crate::security::encryption::SecureStorage::new();
        assert!(!storage.validate_provider_key_format(
            ProviderId::GeminiCloud,
            "sl_abc12345_xxxxxxxxxxxxxxxxxxxxxxxx"
        ));
    }

    #[test]
    fn local_key_validation_accepts_sl_prefix() {
        let storage = crate::security::encryption::SecureStorage::new();
        assert!(storage.validate_provider_key_format(
            ProviderId::LocalServer,
            "sl_abc12345_xxxxxxxxxxxxxxxxxxxxxxxx"
        ));
    }

    #[test]
    fn local_key_validation_rejects_empty() {
        let storage = crate::security::encryption::SecureStorage::new();
        assert!(!storage.validate_provider_key_format(ProviderId::LocalServer, ""));
        assert!(!storage.validate_provider_key_format(ProviderId::LocalServer, "   "));
    }

    #[test]
    fn provider_id_serializes_as_snake_case() {
        let json = serde_json::to_string(&ProviderId::GeminiCloud).unwrap();
        assert_eq!(json, "\"gemini_cloud\"");
        let json = serde_json::to_string(&ProviderId::LocalServer).unwrap();
        assert_eq!(json, "\"local_server\"");
    }

    #[test]
    fn provider_id_deserializes_from_snake_case() {
        let p: ProviderId = serde_json::from_str("\"local_server\"").unwrap();
        assert_eq!(p, ProviderId::LocalServer);
        let p: ProviderId = serde_json::from_str("\"gemini_cloud\"").unwrap();
        assert_eq!(p, ProviderId::GeminiCloud);
    }

    #[test]
    fn output_filename_no_double_extension() {
        let known_extensions = ["txt", "srt", "md"];

        // File already has known extension — don't append
        let name = "report.txt";
        let has_known = name.rsplit('.').next()
            .map(|ext| known_extensions.contains(&ext)).unwrap_or(false);
        assert!(has_known);

        // File has no extension — should append
        let name2 = "report";
        let has_known2 = name2.rsplit('.').next()
            .map(|ext| known_extensions.contains(&ext)).unwrap_or(false);
        assert!(!has_known2);

        // File has unknown extension — should append
        let name3 = "report.wav";
        let has_known3 = name3.rsplit('.').next()
            .map(|ext| known_extensions.contains(&ext)).unwrap_or(false);
        assert!(!has_known3);
    }
}
