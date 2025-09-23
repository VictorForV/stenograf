use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::fs;

#[derive(Debug, Clone)]
pub struct StorageManager {
    base_directory: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub directory: PathBuf,
    pub input_file: Option<PathBuf>,
    pub audio_chunks: Vec<PathBuf>,
    pub transcription_files: Vec<PathBuf>,
    pub final_output: Option<PathBuf>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub last_modified: chrono::DateTime<chrono::Utc>,
    pub total_size_bytes: u64,
}

impl StorageManager {
    pub fn new() -> Self {
        let base_directory = dirs::cache_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("transcription-assistant");

        Self { base_directory }
    }

    pub fn with_base_directory(base_directory: PathBuf) -> Self {
        Self { base_directory }
    }

    pub async fn ensure_base_directory(&self) -> Result<()> {
        if !self.base_directory.exists() {
            fs::create_dir_all(&self.base_directory).await?;
        }
        Ok(())
    }

    pub async fn create_work_directory(&self, input_file: &Path) -> Result<PathBuf> {
        self.ensure_base_directory().await?;

        // Create a unique directory name based on input file and timestamp
        let file_name = input_file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");

        let timestamp = chrono::Utc::now().format("%Y%m%d_%H%M%S");
        let dir_name = format!("{}_{}", file_name, timestamp);

        let work_dir = self.base_directory.join(dir_name);
        fs::create_dir_all(&work_dir).await?;

        // Create subdirectories
        fs::create_dir_all(work_dir.join("chunks")).await?;
        fs::create_dir_all(work_dir.join("transcriptions")).await?;
        fs::create_dir_all(work_dir.join("output")).await?;

        // Create a metadata file
        let metadata = WorkspaceInfo {
            directory: work_dir.clone(),
            input_file: Some(input_file.to_path_buf()),
            audio_chunks: Vec::new(),
            transcription_files: Vec::new(),
            final_output: None,
            created_at: chrono::Utc::now(),
            last_modified: chrono::Utc::now(),
            total_size_bytes: 0,
        };

        self.save_workspace_metadata(&work_dir, &metadata).await?;

        Ok(work_dir)
    }

    pub async fn get_workspace_info(&self, directory: &str) -> Result<WorkspaceInfo> {
        let work_dir = PathBuf::from(directory);
        let metadata_file = work_dir.join("workspace.json");

        if !metadata_file.exists() {
            // Create metadata from existing files
            return self.scan_workspace_directory(&work_dir).await;
        }

        let metadata_content = fs::read_to_string(&metadata_file).await?;
        let mut metadata: WorkspaceInfo = serde_json::from_str(&metadata_content)?;

        // Update last modified time and recalculate size
        metadata.last_modified = chrono::Utc::now();
        metadata.total_size_bytes = self.calculate_directory_size(&work_dir).await?;

        Ok(metadata)
    }

    pub async fn save_workspace_metadata(
        &self,
        work_dir: &Path,
        metadata: &WorkspaceInfo,
    ) -> Result<()> {
        let metadata_file = work_dir.join("workspace.json");
        let metadata_json = serde_json::to_string_pretty(metadata)?;
        fs::write(&metadata_file, metadata_json).await?;
        Ok(())
    }

    pub async fn list_workspaces(&self) -> Result<Vec<WorkspaceInfo>> {
        self.ensure_base_directory().await?;

        let mut workspaces = Vec::new();
        let mut entries = fs::read_dir(&self.base_directory).await?;

        while let Some(entry) = entries.next_entry().await? {
            if entry.file_type().await?.is_dir() {
                if let Ok(workspace_info) = self
                    .get_workspace_info(&entry.path().to_string_lossy())
                    .await
                {
                    workspaces.push(workspace_info);
                }
            }
        }

        // Sort by last modified, most recent first
        workspaces.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));

        Ok(workspaces)
    }

    pub async fn cleanup_directory(&self, directory: &str, keep_results: bool) -> Result<()> {
        let work_dir = PathBuf::from(directory);

        if !work_dir.exists() {
            return Ok(());
        }

        if keep_results {
            // Only remove intermediate files, keep final outputs
            let chunks_dir = work_dir.join("chunks");
            if chunks_dir.exists() {
                fs::remove_dir_all(chunks_dir).await?;
            }

            // Optionally keep transcription files too
            // let transcriptions_dir = work_dir.join("transcriptions");
            // if transcriptions_dir.exists() {
            //     fs::remove_dir_all(transcriptions_dir).await?;
            // }
        } else {
            // Remove entire directory
            fs::remove_dir_all(work_dir).await?;
        }

        Ok(())
    }

    pub async fn cleanup_old_workspaces(&self, days_old: u32) -> Result<u32> {
        let cutoff_date = chrono::Utc::now() - chrono::Duration::days(days_old as i64);
        let workspaces = self.list_workspaces().await?;

        let mut cleaned_count = 0;

        for workspace in workspaces {
            if workspace.created_at < cutoff_date {
                if let Err(e) = self
                    .cleanup_directory(&workspace.directory.to_string_lossy(), false)
                    .await
                {
                    log::warn!(
                        "Failed to cleanup old workspace {:?}: {}",
                        workspace.directory,
                        e
                    );
                } else {
                    cleaned_count += 1;
                }
            }
        }

        Ok(cleaned_count)
    }

    pub fn get_default_work_directory(&self) -> String {
        self.base_directory.to_string_lossy().to_string()
    }

    pub async fn get_chunks_directory(&self, work_dir: &Path) -> PathBuf {
        work_dir.join("chunks")
    }

    pub async fn get_transcriptions_directory(&self, work_dir: &Path) -> PathBuf {
        work_dir.join("transcriptions")
    }

    pub async fn get_output_directory(&self, work_dir: &Path) -> PathBuf {
        work_dir.join("output")
    }

    pub async fn calculate_workspace_size(&self, work_dir: &Path) -> Result<u64> {
        self.calculate_directory_size(work_dir).await
    }

    async fn scan_workspace_directory(&self, work_dir: &Path) -> Result<WorkspaceInfo> {
        let mut audio_chunks = Vec::new();
        let mut transcription_files = Vec::new();
        let mut final_output = None;

        // Scan chunks directory
        let chunks_dir = work_dir.join("chunks");
        if chunks_dir.exists() {
            audio_chunks = self
                .scan_directory_for_files(&chunks_dir, &["wav", "mp3", "m4a"])
                .await?;
        }

        // Scan transcriptions directory
        let transcriptions_dir = work_dir.join("transcriptions");
        if transcriptions_dir.exists() {
            transcription_files = self
                .scan_directory_for_files(&transcriptions_dir, &["txt", "json"])
                .await?;
        }

        // Look for final output
        let output_dir = work_dir.join("output");
        if output_dir.exists() {
            let output_files = self
                .scan_directory_for_files(&output_dir, &["txt", "srt", "vtt"])
                .await?;
            final_output = output_files.into_iter().next();
        }

        let total_size = self.calculate_directory_size(work_dir).await?;

        // Try to determine creation time from directory metadata
        let metadata = fs::metadata(work_dir).await?;
        let created_at = metadata
            .created()
            .or_else(|_| metadata.modified())
            .map(|time| time.into())
            .unwrap_or_else(|_| chrono::Utc::now());

        Ok(WorkspaceInfo {
            directory: work_dir.to_path_buf(),
            input_file: None, // We don't know the original input file
            audio_chunks,
            transcription_files,
            final_output,
            created_at,
            last_modified: chrono::Utc::now(),
            total_size_bytes: total_size,
        })
    }

    async fn scan_directory_for_files(
        &self,
        dir: &Path,
        extensions: &[&str],
    ) -> Result<Vec<PathBuf>> {
        let mut files = Vec::new();

        if !dir.exists() {
            return Ok(files);
        }

        let mut entries = fs::read_dir(dir).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    if extensions.contains(&ext.to_lowercase().as_str()) {
                        files.push(path);
                    }
                }
            }
        }

        files.sort();
        Ok(files)
    }

    async fn calculate_directory_size(&self, dir: &Path) -> Result<u64> {
        let mut total_size = 0u64;

        if !dir.exists() {
            return Ok(0);
        }

        let mut stack = vec![dir.to_path_buf()];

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
}

impl Default for StorageManager {
    fn default() -> Self {
        Self::new()
    }
}
