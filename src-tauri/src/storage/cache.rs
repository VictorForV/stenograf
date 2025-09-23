use anyhow::{anyhow, Result};
use blake3::Hasher;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    pub file_hash: String,
    pub transcription: String,
    pub timestamps: Vec<crate::gemini::models::Timestamp>,
    pub model_used: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub file_size: u64,
    pub tokens_used: u32,
}

#[derive(Debug, Clone)]
pub struct ResultCache {
    cache_directory: PathBuf,
    memory_cache: HashMap<String, CacheEntry>,
    max_memory_entries: usize,
}

impl ResultCache {
    pub fn new(cache_directory: PathBuf) -> Self {
        Self {
            cache_directory,
            memory_cache: HashMap::new(),
            max_memory_entries: 100, // Keep last 100 entries in memory
        }
    }

    pub async fn ensure_cache_directory(&self) -> Result<()> {
        if !self.cache_directory.exists() {
            fs::create_dir_all(&self.cache_directory).await?;
        }
        Ok(())
    }

    pub async fn get_file_hash(&self, file_path: &Path) -> Result<String> {
        let content = fs::read(file_path).await?;
        let mut hasher = Hasher::new();
        hasher.update(&content);
        Ok(hasher.finalize().to_hex().to_string())
    }

    pub async fn cache_transcription(
        &mut self,
        file_path: &Path,
        transcription: &str,
        timestamps: &[crate::gemini::models::Timestamp],
        model_used: &str,
        tokens_used: u32,
    ) -> Result<()> {
        self.ensure_cache_directory().await?;

        let file_hash = self.get_file_hash(file_path).await?;
        let file_size = fs::metadata(file_path).await?.len();

        let entry = CacheEntry {
            file_hash: file_hash.clone(),
            transcription: transcription.to_string(),
            timestamps: timestamps.to_vec(),
            model_used: model_used.to_string(),
            created_at: chrono::Utc::now(),
            file_size,
            tokens_used,
        };

        // Save to disk
        let cache_file = self.cache_directory.join(format!("{}.json", file_hash));
        let entry_json = serde_json::to_string_pretty(&entry)?;
        fs::write(&cache_file, entry_json).await?;

        // Add to memory cache
        self.add_to_memory_cache(file_hash, entry);

        Ok(())
    }

    pub async fn get_cached_transcription(
        &mut self,
        file_path: &Path,
        model_used: &str,
    ) -> Result<Option<CacheEntry>> {
        let file_hash = self.get_file_hash(file_path).await?;

        // Check memory cache first
        if let Some(entry) = self.memory_cache.get(&file_hash) {
            if entry.model_used == model_used {
                return Ok(Some(entry.clone()));
            }
        }

        // Check disk cache
        let cache_file = self.cache_directory.join(format!("{}.json", file_hash));
        if cache_file.exists() {
            let entry_json = fs::read_to_string(&cache_file).await?;
            let entry: CacheEntry = serde_json::from_str(&entry_json)?;

            if entry.model_used == model_used {
                // Add to memory cache for future use
                self.add_to_memory_cache(file_hash, entry.clone());
                return Ok(Some(entry));
            }
        }

        Ok(None)
    }

    pub async fn clear_cache(&mut self) -> Result<()> {
        self.memory_cache.clear();

        if self.cache_directory.exists() {
            let mut entries = fs::read_dir(&self.cache_directory).await?;

            while let Some(entry) = entries.next_entry().await? {
                if entry.file_type().await?.is_file() {
                    fs::remove_file(entry.path()).await?;
                }
            }
        }

        Ok(())
    }

    pub async fn clear_old_cache_entries(&mut self, days_old: u32) -> Result<u32> {
        let cutoff_date = chrono::Utc::now() - chrono::Duration::days(days_old as i64);
        let mut removed_count = 0;

        if !self.cache_directory.exists() {
            return Ok(0);
        }

        let mut entries = fs::read_dir(&self.cache_directory).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("json") {
                // Try to read the cache entry to check its date
                if let Ok(entry_json) = fs::read_to_string(&path).await {
                    if let Ok(cache_entry) = serde_json::from_str::<CacheEntry>(&entry_json) {
                        if cache_entry.created_at < cutoff_date {
                            if let Err(e) = fs::remove_file(&path).await {
                                log::warn!("Failed to remove old cache file {:?}: {}", path, e);
                            } else {
                                removed_count += 1;
                                // Also remove from memory cache
                                self.memory_cache.remove(&cache_entry.file_hash);
                            }
                        }
                    }
                }
            }
        }

        Ok(removed_count)
    }

    pub async fn get_cache_stats(&self) -> Result<CacheStats> {
        let mut total_files = 0;
        let mut total_size = 0;
        let mut oldest_entry = None;
        let mut newest_entry = None;

        if !self.cache_directory.exists() {
            return Ok(CacheStats {
                total_entries: 0,
                total_size_bytes: 0,
                memory_entries: self.memory_cache.len(),
                oldest_entry: None,
                newest_entry: None,
            });
        }

        let mut entries = fs::read_dir(&self.cache_directory).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("json") {
                total_files += 1;
                total_size += entry.metadata().await?.len();

                // Try to read the entry to get timestamps
                if let Ok(entry_json) = fs::read_to_string(&path).await {
                    if let Ok(cache_entry) = serde_json::from_str::<CacheEntry>(&entry_json) {
                        if oldest_entry.is_none() || cache_entry.created_at < oldest_entry.unwrap()
                        {
                            oldest_entry = Some(cache_entry.created_at);
                        }
                        if newest_entry.is_none() || cache_entry.created_at > newest_entry.unwrap()
                        {
                            newest_entry = Some(cache_entry.created_at);
                        }
                    }
                }
            }
        }

        Ok(CacheStats {
            total_entries: total_files,
            total_size_bytes: total_size,
            memory_entries: self.memory_cache.len(),
            oldest_entry,
            newest_entry,
        })
    }

    pub async fn invalidate_cache_for_file(&mut self, file_path: &Path) -> Result<()> {
        let file_hash = self.get_file_hash(file_path).await?;

        // Remove from memory cache
        self.memory_cache.remove(&file_hash);

        // Remove from disk cache
        let cache_file = self.cache_directory.join(format!("{}.json", file_hash));
        if cache_file.exists() {
            fs::remove_file(&cache_file).await?;
        }

        Ok(())
    }

    fn add_to_memory_cache(&mut self, file_hash: String, entry: CacheEntry) {
        // If memory cache is full, remove oldest entry
        if self.memory_cache.len() >= self.max_memory_entries {
            if let Some((oldest_key, _)) = self
                .memory_cache
                .iter()
                .min_by_key(|(_, entry)| entry.created_at)
                .map(|(k, v)| (k.clone(), v.clone()))
            {
                self.memory_cache.remove(&oldest_key);
            }
        }

        self.memory_cache.insert(file_hash, entry);
    }

    pub fn get_memory_cache_size(&self) -> usize {
        self.memory_cache.len()
    }

    pub fn clear_memory_cache(&mut self) {
        self.memory_cache.clear();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStats {
    pub total_entries: u32,
    pub total_size_bytes: u64,
    pub memory_entries: usize,
    pub oldest_entry: Option<chrono::DateTime<chrono::Utc>>,
    pub newest_entry: Option<chrono::DateTime<chrono::Utc>>,
}
