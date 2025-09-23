use anyhow::Result;
use std::path::{Path, PathBuf};
use tokio::fs;

#[derive(Debug, Clone)]
pub struct TempFileCleanup {
    temp_directories: Vec<PathBuf>,
    auto_cleanup: bool,
}

impl TempFileCleanup {
    pub fn new(auto_cleanup: bool) -> Self {
        Self {
            temp_directories: Vec::new(),
            auto_cleanup,
        }
    }

    pub fn add_temp_directory(&mut self, directory: PathBuf) {
        if !self.temp_directories.contains(&directory) {
            self.temp_directories.push(directory);
        }
    }

    pub async fn cleanup_directory(&self, directory: &Path, keep_final_output: bool) -> Result<()> {
        if !directory.exists() {
            return Ok(());
        }

        if keep_final_output {
            // Remove only intermediate files
            let chunks_dir = directory.join("chunks");
            if chunks_dir.exists() {
                self.remove_directory_contents(&chunks_dir).await?;
            }

            // Optionally keep transcription files
            // let transcriptions_dir = directory.join("transcriptions");
            // if transcriptions_dir.exists() {
            //     self.remove_directory_contents(&transcriptions_dir).await?;
            // }
        } else {
            // Remove entire directory
            fs::remove_dir_all(directory).await?;
        }

        Ok(())
    }

    pub async fn cleanup_all_registered(&self, keep_final_output: bool) -> Result<Vec<PathBuf>> {
        let mut cleaned = Vec::new();

        for directory in &self.temp_directories {
            if let Err(e) = self.cleanup_directory(directory, keep_final_output).await {
                log::warn!("Failed to cleanup directory {:?}: {}", directory, e);
            } else {
                cleaned.push(directory.clone());
            }
        }

        Ok(cleaned)
    }

    pub async fn cleanup_by_pattern(&self, base_directory: &Path, pattern: &str) -> Result<u32> {
        let mut cleaned_count = 0;

        if !base_directory.exists() {
            return Ok(0);
        }

        let mut entries = fs::read_dir(base_directory).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.is_dir() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if self.matches_pattern(name, pattern) {
                        if let Err(e) = fs::remove_dir_all(&path).await {
                            log::warn!("Failed to cleanup directory {:?}: {}", path, e);
                        } else {
                            cleaned_count += 1;
                        }
                    }
                }
            }
        }

        Ok(cleaned_count)
    }

    pub async fn cleanup_empty_directories(&self, base_directory: &Path) -> Result<u32> {
        let mut cleaned_count = 0;

        if !base_directory.exists() {
            return Ok(0);
        }

        let empty_dirs = self.find_empty_directories(base_directory).await?;

        for dir in empty_dirs {
            if let Err(e) = fs::remove_dir(&dir).await {
                log::warn!("Failed to remove empty directory {:?}: {}", dir, e);
            } else {
                cleaned_count += 1;
            }
        }

        Ok(cleaned_count)
    }

    pub async fn cleanup_files_older_than(&self, directory: &Path, days: u32) -> Result<u32> {
        let cutoff_time = std::time::SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(days as u64 * 24 * 60 * 60))
            .unwrap_or(std::time::UNIX_EPOCH);

        let mut cleaned_count = 0;

        if !directory.exists() {
            return Ok(0);
        }

        let files_to_remove = self.find_old_files(directory, cutoff_time).await?;

        for file in files_to_remove {
            if let Err(e) = fs::remove_file(&file).await {
                log::warn!("Failed to remove old file {:?}: {}", file, e);
            } else {
                cleaned_count += 1;
            }
        }

        Ok(cleaned_count)
    }

    pub async fn get_directory_size(&self, directory: &Path) -> Result<u64> {
        let mut total_size = 0u64;

        if !directory.exists() {
            return Ok(0);
        }

        let mut stack = vec![directory.to_path_buf()];

        while let Some(current_dir) = stack.pop() {
            let mut entries = fs::read_dir(&current_dir).await?;

            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                let metadata = entry.metadata().await?;

                if metadata.is_file() {
                    total_size += metadata.len();
                } else if metadata.is_dir() {
                    stack.push(path);
                }
            }
        }

        Ok(total_size)
    }

    pub async fn cleanup_by_size_limit(
        &self,
        directory: &Path,
        max_size_bytes: u64,
    ) -> Result<u32> {
        let current_size = self.get_directory_size(directory).await?;

        if current_size <= max_size_bytes {
            return Ok(0);
        }

        // Find files sorted by access time (oldest first)
        let mut files_with_times = self.get_files_with_access_times(directory).await?;
        files_with_times.sort_by_key(|(_, time)| *time);

        let mut cleaned_count = 0;
        let mut current_size = current_size;

        for (file_path, _) in files_with_times {
            if current_size <= max_size_bytes {
                break;
            }

            if let Ok(metadata) = fs::metadata(&file_path).await {
                let file_size = metadata.len();

                if let Err(e) = fs::remove_file(&file_path).await {
                    log::warn!("Failed to remove file {:?}: {}", file_path, e);
                } else {
                    current_size = current_size.saturating_sub(file_size);
                    cleaned_count += 1;
                }
            }
        }

        Ok(cleaned_count)
    }

    pub fn get_registered_directories(&self) -> &[PathBuf] {
        &self.temp_directories
    }

    pub fn clear_registered_directories(&mut self) {
        self.temp_directories.clear();
    }

    pub fn is_auto_cleanup_enabled(&self) -> bool {
        self.auto_cleanup
    }

    pub fn set_auto_cleanup(&mut self, enabled: bool) {
        self.auto_cleanup = enabled;
    }

    async fn remove_directory_contents(&self, directory: &Path) -> Result<()> {
        let mut entries = fs::read_dir(directory).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.is_file() {
                fs::remove_file(&path).await?;
            } else if path.is_dir() {
                fs::remove_dir_all(&path).await?;
            }
        }

        Ok(())
    }

    fn matches_pattern(&self, name: &str, pattern: &str) -> bool {
        // Simple pattern matching - could be enhanced with regex
        if pattern.contains('*') {
            let parts: Vec<&str> = pattern.split('*').collect();
            if parts.len() == 2 {
                name.starts_with(parts[0]) && name.ends_with(parts[1])
            } else {
                false
            }
        } else {
            name == pattern
        }
    }

    async fn find_empty_directories(&self, directory: &Path) -> Result<Vec<PathBuf>> {
        let mut empty_dirs = Vec::new();
        let mut stack = vec![directory.to_path_buf()];

        while let Some(current_dir) = stack.pop() {
            let mut entries = fs::read_dir(&current_dir).await?;
            let mut has_entries = false;

            while let Some(entry) = entries.next_entry().await? {
                has_entries = true;
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                }
            }

            if !has_entries && current_dir != directory {
                empty_dirs.push(current_dir);
            }
        }

        Ok(empty_dirs)
    }

    async fn find_old_files(
        &self,
        directory: &Path,
        cutoff_time: std::time::SystemTime,
    ) -> Result<Vec<PathBuf>> {
        let mut old_files = Vec::new();
        let mut stack = vec![directory.to_path_buf()];

        while let Some(current_dir) = stack.pop() {
            let mut entries = fs::read_dir(&current_dir).await?;

            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                let metadata = entry.metadata().await?;

                if metadata.is_file() {
                    if let Ok(modified_time) = metadata.modified() {
                        if modified_time < cutoff_time {
                            old_files.push(path);
                        }
                    }
                } else if metadata.is_dir() {
                    stack.push(path);
                }
            }
        }

        Ok(old_files)
    }

    async fn get_files_with_access_times(
        &self,
        directory: &Path,
    ) -> Result<Vec<(PathBuf, std::time::SystemTime)>> {
        let mut files_with_times = Vec::new();
        let mut stack = vec![directory.to_path_buf()];

        while let Some(current_dir) = stack.pop() {
            let mut entries = fs::read_dir(&current_dir).await?;

            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                let metadata = entry.metadata().await?;

                if metadata.is_file() {
                    let access_time = metadata
                        .accessed()
                        .or_else(|_| metadata.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    files_with_times.push((path, access_time));
                } else if metadata.is_dir() {
                    stack.push(path);
                }
            }
        }

        Ok(files_with_times)
    }
}

impl Drop for TempFileCleanup {
    fn drop(&mut self) {
        if self.auto_cleanup {
            // Attempt cleanup on drop, but don't block since we can't async here
            // In a real implementation, you might want to spawn a background task
            for directory in &self.temp_directories {
                if directory.exists() {
                    if let Err(e) = std::fs::remove_dir_all(directory) {
                        log::warn!("Failed to cleanup directory {:?} on drop: {}", directory, e);
                    }
                }
            }
        }
    }
}
