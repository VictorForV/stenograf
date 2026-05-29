use anyhow::{anyhow, Result};
use keyring::Entry;

pub struct SecureStorage {
    service_name: String,
}

impl SecureStorage {
    pub fn new() -> Self {
        let storage = Self {
            service_name: "stenograf".to_string(),
        };
        storage.migrate_from_old_service();
        storage
    }

    pub fn with_service_name(service_name: String) -> Self {
        Self { service_name }
    }

    /// One-time migration of API key from old service name to new one.
    fn migrate_from_old_service(&self) {
        let old_entry = match Entry::new("transcription-assistant", "gemini_api_key") {
            Ok(e) => e,
            Err(_) => return,
        };
        let key = match old_entry.get_password() {
            Ok(k) => k,
            Err(_) => return,
        };
        if let Ok(new_entry) = Entry::new(&self.service_name, "gemini_api_key") {
            if new_entry.get_password().is_err() {
                let _ = new_entry.set_password(&key);
            }
        }
        let _ = old_entry.delete_password();
    }

    pub async fn store_api_key(&self, key: &str) -> Result<()> {
        let entry = Entry::new(&self.service_name, "gemini_api_key")
            .map_err(|e| anyhow!("Failed to create keyring entry: {}", e))?;

        entry
            .set_password(key)
            .map_err(|e| anyhow!("Failed to store API key: {}", e))?;

        Ok(())
    }

    pub async fn retrieve_api_key(&self) -> Result<String> {
        let entry = Entry::new(&self.service_name, "gemini_api_key")
            .map_err(|e| anyhow!("Failed to create keyring entry: {}", e))?;

        entry
            .get_password()
            .map_err(|e| anyhow!("Failed to retrieve API key: {}", e))
    }

    pub async fn delete_api_key(&self) -> Result<()> {
        let entry = Entry::new(&self.service_name, "gemini_api_key")
            .map_err(|e| anyhow!("Failed to create keyring entry: {}", e))?;

        entry
            .delete_password()
            .map_err(|e| anyhow!("Failed to delete API key: {}", e))?;

        Ok(())
    }

    pub async fn has_api_key(&self) -> bool {
        self.retrieve_api_key().await.is_ok()
    }

    pub async fn validate_stored_key(&self) -> Result<bool> {
        let key = self.retrieve_api_key().await?;
        Ok(self.validate_key_format(&key))
    }

    fn validate_key_format(&self, key: &str) -> bool {
        // Basic validation for Gemini API key format
        // Legacy keys: 39 chars, alphanumeric + dashes + underscores
        // New keys (2025+): longer, contain dots, e.g. "AQ.Ab8RN6IUYcgi5..."
        use regex::Regex;
        lazy_static::lazy_static! {
            static ref API_KEY_REGEX: Regex = Regex::new(r"^[A-Za-z0-9\-_.]{20,200}$").unwrap();
        }

        !key.is_empty() && API_KEY_REGEX.is_match(key)
    }

    pub async fn update_api_key(&self, new_key: &str) -> Result<()> {
        // Validate the new key format before storing
        if !self.validate_key_format(new_key) {
            return Err(anyhow!("Invalid API key format"));
        }

        // Store the new key (this will overwrite any existing key)
        self.store_api_key(new_key).await
    }

    pub async fn get_service_name(&self) -> &str {
        &self.service_name
    }
}

impl Default for SecureStorage {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_api_key_validation() {
        let storage = SecureStorage::new();

        // Test valid format (legacy)
        assert!(storage.validate_key_format("test_valid_key_abcdefghijklmnop"));
        // Test valid format (new Gemini key with dot)
        assert!(storage.validate_key_format("AQ.fake_test_key_12345678901234567890_example"));

        // Test invalid formats
        assert!(!storage.validate_key_format(""));
        assert!(!storage.validate_key_format("too_short"));
        assert!(!storage.validate_key_format("contains spaces and special chars!"));
        assert!(!storage.validate_key_format("a".repeat(201).as_str())); // Too long
    }

    #[tokio::test]
    async fn test_storage_operations() {
        // Use a test service name to avoid conflicts
        let storage = SecureStorage::with_service_name("transcription-assistant-test".to_string());

        let test_key = "test_valid_key_abcdefghijklmnop";

        // Clean up any existing test data
        let _ = storage.delete_api_key().await;

        // Initially should not have a key
        assert!(!storage.has_api_key().await);

        // Store a key — skip test if no secret service is available (e.g. CI, Docker)
        match storage.store_api_key(test_key).await {
            Err(e) if e.to_string().contains("secret service") || e.to_string().contains("dbus") => {
                eprintln!("Skipping test_storage_operations: no secret service available");
                return;
            }
            other => other.expect("Should store key"),
        };

        // Should now have a key
        assert!(storage.has_api_key().await);

        // Should retrieve the same key
        let retrieved = storage
            .retrieve_api_key()
            .await
            .expect("Should retrieve key");
        assert_eq!(retrieved, test_key);

        // Should validate as correct format
        assert!(storage
            .validate_stored_key()
            .await
            .expect("Should validate"));

        // Delete the key
        storage.delete_api_key().await.expect("Should delete key");

        // Should no longer have a key
        assert!(!storage.has_api_key().await);

        // Cleanup
        let _ = storage.delete_api_key().await;
    }
}
