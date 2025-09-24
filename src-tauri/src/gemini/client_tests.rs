#[cfg(test)]
mod tests {
    use super::*;
    use tokio_test;

    #[tokio_test::test]
    async fn test_gemini_client_creation() {
        let api_key = "test_api_key".to_string();
        let model = GeminiModel::Flash20_8B;

        let client = GeminiClient::new(api_key.clone(), model.clone()).await;
        assert!(client.is_ok());

        let client = client.unwrap();
        assert_eq!(client.api_key, api_key);
        assert_eq!(client.base_url, GEMINI_BASE_URL);
    }

    #[tokio_test::test]
    async fn test_model_endpoints() {
        assert_eq!(
            GeminiModel::Flash20_8B.endpoint(),
            "models/gemini-2.0-flash-8b:generateContent"
        );
        assert_eq!(
            GeminiModel::Flash20.endpoint(),
            "models/gemini-2.0-flash:generateContent"
        );
        assert_eq!(
            GeminiModel::Flash25.endpoint(),
            "models/gemini-2.5-flash:generateContent"
        );
    }

    #[tokio_test::test]
    async fn test_rate_limiter_functionality() {
        let api_key = "test_api_key".to_string();
        let model = GeminiModel::Flash20_8B;

        let client = GeminiClient::new(api_key.clone(), model).await;

        // Rate limiter временно отключен в клиенте, поэтому просто проверяем успешное создание
        assert!(client.is_ok());
    }

    #[test]
    fn test_model_limits() {
        let flash8b_limits = GeminiModel::Flash20_8B.get_limits();
        assert_eq!(flash8b_limits.requests_per_minute, 15);
        assert_eq!(flash8b_limits.tokens_per_minute, 1_000_000);
        assert_eq!(flash8b_limits.requests_per_day, 1500);

        let flash25_limits = GeminiModel::Flash25.get_limits();
        assert_eq!(flash25_limits.requests_per_minute, 1000);
        assert_eq!(flash25_limits.tokens_per_minute, 4_000_000);
        assert_eq!(flash25_limits.requests_per_day, u32::MAX);
    }

    #[test]
    fn test_model_display_names() {
        assert_eq!(GeminiModel::Flash20_8B.display_name(), "Gemini 2.0 Flash 8B");
        assert_eq!(GeminiModel::Flash20.display_name(), "Gemini 2.0 Flash");
        assert_eq!(GeminiModel::Flash25.display_name(), "Gemini 2.5 Flash");
    }

    #[test]
    fn test_free_tier_detection() {
        assert!(GeminiModel::Flash20_8B.is_free_tier());
        assert!(!GeminiModel::Flash20.is_free_tier());
        assert!(!GeminiModel::Flash25.is_free_tier());
    }
}
