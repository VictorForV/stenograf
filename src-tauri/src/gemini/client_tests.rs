#[cfg(test)]
mod tests {
    use super::*;
    use tokio_test;

    #[tokio_test::test]
    async fn test_gemini_client_creation() {
        let api_key = "test_api_key".to_string();
        let model = GeminiModel::Flash8B;

        let client = GeminiClient::new(api_key.clone(), model.clone()).await;
        assert!(client.is_ok());

        let client = client.unwrap();
        assert_eq!(client.api_key, api_key);
        assert_eq!(client.base_url, GEMINI_BASE_URL);
    }

    #[tokio_test::test]
    async fn test_model_endpoints() {
        assert_eq!(
            GeminiModel::Flash8B.endpoint(),
            "models/gemini-1.5-flash:generateContent"
        );
        assert_eq!(
            GeminiModel::Flash20.endpoint(),
            "models/gemini-1.5-pro:generateContent"
        );
        assert_eq!(
            GeminiModel::Pro15.endpoint(),
            "models/gemini-1.5-pro-latest:generateContent"
        );
    }

    #[tokio_test::test]
    async fn test_rate_limiter_functionality() {
        let api_key = "test_api_key".to_string();
        let model = GeminiModel::Flash8B;

        let client = GeminiClient::new(api_key.clone(), model).await.unwrap();

        // First request should pass
        let result = client.rate_limiter.check_key(&api_key);
        assert!(result.is_ok());
    }

    #[test]
    fn test_model_limits() {
        let flash8b_limits = GeminiModel::Flash8B.get_limits();
        assert_eq!(flash8b_limits.requests_per_minute, 15);
        assert_eq!(flash8b_limits.tokens_per_minute, 1_000_000);
        assert_eq!(flash8b_limits.requests_per_day, 1500);

        let pro_limits = GeminiModel::Pro15.get_limits();
        assert_eq!(pro_limits.requests_per_minute, 360);
        assert_eq!(pro_limits.tokens_per_minute, 4_000_000);
        assert_eq!(pro_limits.requests_per_day, u32::MAX);
    }

    #[test]
    fn test_model_display_names() {
        assert_eq!(GeminiModel::Flash8B.display_name(), "Gemini 1.5 Flash");
        assert_eq!(GeminiModel::Flash20.display_name(), "Gemini 1.5 Pro");
        assert_eq!(GeminiModel::Pro15.display_name(), "Gemini 1.5 Pro Latest");
    }

    #[test]
    fn test_free_tier_detection() {
        assert!(GeminiModel::Flash8B.is_free_tier());
        assert!(!GeminiModel::Flash20.is_free_tier());
        assert!(!GeminiModel::Pro15.is_free_tier());
    }
}