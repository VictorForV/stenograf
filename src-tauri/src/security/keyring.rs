use anyhow::{anyhow, Result};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct KeyringManager {
    service_name: String,
    stored_keys: HashMap<String, String>,
}

impl KeyringManager {
    pub fn new(service_name: String) -> Self {
        Self {
            service_name,
            stored_keys: HashMap::new(),
        }
    }

    pub async fn store_key(&mut self, key_name: &str, key_value: &str) -> Result<()> {
        use keyring::Entry;

        let entry = Entry::new(&self.service_name, key_name)
            .map_err(|e| anyhow!("Failed to create keyring entry: {}", e))?;

        entry
            .set_password(key_value)
            .map_err(|e| anyhow!("Failed to store key '{}': {}", key_name, e))?;

        // Also cache in memory for this session
        self.stored_keys
            .insert(key_name.to_string(), key_value.to_string());

        Ok(())
    }

    pub async fn retrieve_key(&mut self, key_name: &str) -> Result<String> {
        // First check memory cache
        if let Some(cached_key) = self.stored_keys.get(key_name) {
            return Ok(cached_key.clone());
        }

        // If not in cache, try keyring
        use keyring::Entry;

        let entry = Entry::new(&self.service_name, key_name)
            .map_err(|e| anyhow!("Failed to create keyring entry: {}", e))?;

        let key_value = entry
            .get_password()
            .map_err(|e| anyhow!("Failed to retrieve key '{}': {}", key_name, e))?;

        // Cache for future use
        self.stored_keys
            .insert(key_name.to_string(), key_value.clone());

        Ok(key_value)
    }

    pub async fn delete_key(&mut self, key_name: &str) -> Result<()> {
        use keyring::Entry;

        let entry = Entry::new(&self.service_name, key_name)
            .map_err(|e| anyhow!("Failed to create keyring entry: {}", e))?;

        entry
            .delete_password()
            .map_err(|e| anyhow!("Failed to delete key '{}': {}", key_name, e))?;

        // Remove from memory cache
        self.stored_keys.remove(key_name);

        Ok(())
    }

    pub async fn has_key(&mut self, key_name: &str) -> bool {
        // Check memory cache first
        if self.stored_keys.contains_key(key_name) {
            return true;
        }

        // Check keyring
        self.retrieve_key(key_name).await.is_ok()
    }

    pub async fn list_keys(&self) -> Vec<String> {
        // Note: This only returns keys that have been accessed in this session
        // The keyring doesn't provide a way to enumerate all stored keys
        self.stored_keys.keys().cloned().collect()
    }

    pub async fn clear_memory_cache(&mut self) {
        self.stored_keys.clear();
    }

    pub fn get_service_name(&self) -> &str {
        &self.service_name
    }

    pub async fn update_key(&mut self, key_name: &str, new_value: &str) -> Result<()> {
        // This is essentially the same as store_key, but with explicit naming
        self.store_key(key_name, new_value).await
    }

    pub async fn backup_keys(&mut self) -> Result<HashMap<String, String>> {
        // Return a copy of all keys currently in memory
        // Note: This doesn't include keys that might be in keyring but not loaded
        Ok(self.stored_keys.clone())
    }

    pub async fn restore_keys(&mut self, keys: HashMap<String, String>) -> Result<()> {
        // Store all provided keys
        for (key_name, key_value) in keys {
            self.store_key(&key_name, &key_value).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_keyring_operations() {
        let mut manager = KeyringManager::new("transcription-assistant-test".to_string());

        let key_name = "test_api_key";
        let key_value = "test_value_12345";

        // Clean up any existing test data
        let _ = manager.delete_key(key_name).await;

        // Initially should not have the key
        assert!(!manager.has_key(key_name).await);

        // Store a key
        manager
            .store_key(key_name, key_value)
            .await
            .expect("Should store key");

        // Should now have the key
        assert!(manager.has_key(key_name).await);

        // Should retrieve the same key
        let retrieved = manager
            .retrieve_key(key_name)
            .await
            .expect("Should retrieve key");
        assert_eq!(retrieved, key_value);

        // Update the key
        let new_value = "updated_value_67890";
        manager
            .update_key(key_name, new_value)
            .await
            .expect("Should update key");

        // Should retrieve the updated key
        let updated = manager
            .retrieve_key(key_name)
            .await
            .expect("Should retrieve updated key");
        assert_eq!(updated, new_value);

        // Delete the key
        manager
            .delete_key(key_name)
            .await
            .expect("Should delete key");

        // Should no longer have the key
        assert!(!manager.has_key(key_name).await);

        // Cleanup
        let _ = manager.delete_key(key_name).await;
    }

    #[tokio::test]
    async fn test_memory_cache() {
        let mut manager = KeyringManager::new("transcription-assistant-test".to_string());

        let key_name = "cache_test_key";
        let key_value = "cache_test_value";

        // Store a key
        manager
            .store_key(key_name, key_value)
            .await
            .expect("Should store key");

        // Verify it's in the cache
        assert!(manager.stored_keys.contains_key(key_name));

        // Clear memory cache
        manager.clear_memory_cache().await;

        // Should no longer be in memory cache
        assert!(!manager.stored_keys.contains_key(key_name));

        // But should still be retrievable from keyring
        let retrieved = manager
            .retrieve_key(key_name)
            .await
            .expect("Should retrieve from keyring");
        assert_eq!(retrieved, key_value);

        // Should now be back in cache
        assert!(manager.stored_keys.contains_key(key_name));

        // Cleanup
        let _ = manager.delete_key(key_name).await;
    }
}
