use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineCheckpoint {
    pub timestamp: DateTime<Utc>,
    pub stage: PipelineStage,
    pub input_file: PathBuf,
    pub work_directory: PathBuf,
    pub config_hash: String,
    pub completed_chunks: Vec<PathBuf>,
    pub completed_transcriptions: Vec<PathBuf>,
    pub overall_progress: f32,
    pub stage_progress: f32,
    pub error_count: u32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum PipelineStage {
    NotStarted,
    Splitting,
    SplittingCompleted,
    Transcribing,
    TranscribingCompleted,
    Merging,
    MergingCompleted,
    Completed,
    Failed { stage: String, error: String },
}

impl PipelineStage {
    pub fn is_completed(&self) -> bool {
        matches!(self, Self::Completed)
    }

    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }

    pub fn can_resume(&self) -> bool {
        !matches!(self, Self::NotStarted | Self::Completed | Self::Failed { .. })
    }

    pub fn get_display_name(&self) -> &str {
        match self {
            Self::NotStarted => "Not Started",
            Self::Splitting => "Splitting Audio",
            Self::SplittingCompleted => "Splitting Completed",
            Self::Transcribing => "Transcribing",
            Self::TranscribingCompleted => "Transcription Completed",
            Self::Merging => "Merging Results",
            Self::MergingCompleted => "Merging Completed",
            Self::Completed => "Completed",
            Self::Failed { stage, .. } => stage,
        }
    }
}

pub struct CheckpointManager {
    checkpoint_dir: PathBuf,
}

impl CheckpointManager {
    pub fn new(work_dir: &Path) -> Self {
        Self {
            checkpoint_dir: work_dir.join(".checkpoints"),
        }
    }

    pub async fn ensure_checkpoint_directory(&self) -> Result<()> {
        fs::create_dir_all(&self.checkpoint_dir).await?;
        Ok(())
    }

    pub async fn save_checkpoint(&self, checkpoint: &PipelineCheckpoint) -> Result<()> {
        self.ensure_checkpoint_directory().await?;

        let checkpoint_file = self.checkpoint_dir.join("latest.json");
        let checkpoint_json = serde_json::to_string_pretty(checkpoint)?;

        // Write to temporary file first, then rename for atomic operation
        let temp_file = checkpoint_file.with_extension("tmp");
        fs::write(&temp_file, checkpoint_json).await?;
        fs::rename(&temp_file, &checkpoint_file).await?;

        // Also save with timestamp for history
        let history_file = self.checkpoint_dir.join(format!(
            "{}.json",
            checkpoint.timestamp.format("%Y%m%d_%H%M%S")
        ));
        let checkpoint_json = serde_json::to_string_pretty(checkpoint)?;
        fs::write(history_file, checkpoint_json).await?;

        log::info!("Saved checkpoint at stage: {:?}", checkpoint.stage);
        Ok(())
    }

    pub async fn load_checkpoint(&self) -> Result<Option<PipelineCheckpoint>> {
        let checkpoint_file = self.checkpoint_dir.join("latest.json");

        if !checkpoint_file.exists() {
            return Ok(None);
        }

        let content = fs::read_to_string(&checkpoint_file).await?;
        let checkpoint: PipelineCheckpoint = serde_json::from_str(&content)?;

        log::info!("Loaded checkpoint from stage: {:?}", checkpoint.stage);
        Ok(Some(checkpoint))
    }

    pub async fn clear_checkpoint(&self) -> Result<()> {
        let checkpoint_file = self.checkpoint_dir.join("latest.json");
        if checkpoint_file.exists() {
            fs::remove_file(checkpoint_file).await?;
            log::info!("Cleared latest checkpoint");
        }
        Ok(())
    }

    pub async fn list_checkpoints(&self) -> Result<Vec<PipelineCheckpoint>> {
        if !self.checkpoint_dir.exists() {
            return Ok(Vec::new());
        }

        let mut entries = fs::read_dir(&self.checkpoint_dir).await?;
        let mut checkpoints = Vec::new();

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.is_file()
                && path.extension().and_then(|ext| ext.to_str()) == Some("json")
                && path.file_name().unwrap_or_default() != "latest.json"
            {
                match fs::read_to_string(&path).await {
                    Ok(content) => match serde_json::from_str::<PipelineCheckpoint>(&content) {
                        Ok(checkpoint) => checkpoints.push(checkpoint),
                        Err(e) => log::warn!("Failed to parse checkpoint {:?}: {}", path, e),
                    },
                    Err(e) => log::warn!("Failed to read checkpoint {:?}: {}", path, e),
                }
            }
        }

        // Sort by timestamp, newest first
        checkpoints.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        Ok(checkpoints)
    }

    pub async fn cleanup_old_checkpoints(&self, keep_count: usize) -> Result<()> {
        let mut checkpoints = self.list_checkpoints().await?;

        if checkpoints.len() <= keep_count {
            return Ok(());
        }

        // Remove old checkpoints
        for checkpoint in checkpoints.drain(keep_count..) {
            let filename = format!("{}.json", checkpoint.timestamp.format("%Y%m%d_%H%M%S"));
            let file_path = self.checkpoint_dir.join(filename);

            if file_path.exists() {
                match fs::remove_file(&file_path).await {
                    Ok(_) => log::info!("Removed old checkpoint: {:?}", file_path),
                    Err(e) => log::warn!("Failed to remove checkpoint {:?}: {}", file_path, e),
                }
            }
        }

        Ok(())
    }
}

impl PipelineCheckpoint {
    pub fn new(input_file: PathBuf, work_directory: PathBuf, config_hash: String) -> Self {
        Self {
            timestamp: Utc::now(),
            stage: PipelineStage::NotStarted,
            input_file,
            work_directory,
            config_hash,
            completed_chunks: Vec::new(),
            completed_transcriptions: Vec::new(),
            overall_progress: 0.0,
            stage_progress: 0.0,
            error_count: 0,
            last_error: None,
        }
    }

    pub fn update_stage(&mut self, stage: PipelineStage) {
        self.stage = stage;
        self.timestamp = Utc::now();

        // Reset stage progress when moving to new stage
        self.stage_progress = 0.0;
    }

    pub fn update_progress(&mut self, overall: f32, stage: f32) {
        self.overall_progress = overall.clamp(0.0, 100.0);
        self.stage_progress = stage.clamp(0.0, 100.0);
        self.timestamp = Utc::now();
    }

    pub fn add_completed_chunk(&mut self, chunk_path: PathBuf) {
        if !self.completed_chunks.contains(&chunk_path) {
            self.completed_chunks.push(chunk_path);
        }
    }

    pub fn add_completed_transcription(&mut self, transcription_path: PathBuf) {
        if !self.completed_transcriptions.contains(&transcription_path) {
            self.completed_transcriptions.push(transcription_path);
        }
    }

    pub fn record_error(&mut self, error: String) {
        self.error_count += 1;
        self.last_error = Some(error);
        self.timestamp = Utc::now();
    }

    pub fn can_resume_from(&self, other_config_hash: &str) -> bool {
        self.config_hash == other_config_hash
            && self.stage.can_resume()
            && self.work_directory.exists()
            && self.input_file.exists()
    }

    pub fn get_resume_description(&self) -> String {
        match &self.stage {
            PipelineStage::Splitting => {
                format!("Resume from splitting stage ({}% complete)", self.stage_progress)
            }
            PipelineStage::SplittingCompleted => {
                format!("Resume from transcription stage ({} chunks ready)", self.completed_chunks.len())
            }
            PipelineStage::Transcribing => {
                format!(
                    "Resume transcription ({}/{} chunks completed)",
                    self.completed_transcriptions.len(),
                    self.completed_chunks.len()
                )
            }
            PipelineStage::TranscribingCompleted => {
                format!("Resume from merging stage ({} transcriptions ready)", self.completed_transcriptions.len())
            }
            PipelineStage::Merging => {
                format!("Resume merging ({}% complete)", self.stage_progress)
            }
            _ => format!("Resume from stage: {}", self.stage.get_display_name()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_checkpoint_creation() {
        let temp_dir = TempDir::new().unwrap();
        let input_file = temp_dir.path().join("input.mp3");
        let work_dir = temp_dir.path().join("work");

        let checkpoint = PipelineCheckpoint::new(
            input_file.clone(),
            work_dir.clone(),
            "test_hash".to_string(),
        );

        assert_eq!(checkpoint.input_file, input_file);
        assert_eq!(checkpoint.work_directory, work_dir);
        assert_eq!(checkpoint.config_hash, "test_hash");
        assert_eq!(checkpoint.stage, PipelineStage::NotStarted);
        assert_eq!(checkpoint.overall_progress, 0.0);
        assert_eq!(checkpoint.error_count, 0);
    }

    #[tokio::test]
    async fn test_checkpoint_manager() {
        let temp_dir = TempDir::new().unwrap();
        let work_dir = temp_dir.path().join("work");
        let manager = CheckpointManager::new(&work_dir);

        let mut checkpoint = PipelineCheckpoint::new(
            temp_dir.path().join("input.mp3"),
            work_dir.clone(),
            "test_hash".to_string(),
        );

        // Save and load checkpoint
        manager.save_checkpoint(&checkpoint).await.unwrap();
        let loaded = manager.load_checkpoint().await.unwrap();

        assert!(loaded.is_some());
        let loaded = loaded.unwrap();
        assert_eq!(loaded.config_hash, checkpoint.config_hash);
        assert_eq!(loaded.stage, checkpoint.stage);

        // Update and save again
        checkpoint.update_stage(PipelineStage::Splitting);
        checkpoint.update_progress(25.0, 50.0);
        manager.save_checkpoint(&checkpoint).await.unwrap();

        let loaded = manager.load_checkpoint().await.unwrap().unwrap();
        assert_eq!(loaded.stage, PipelineStage::Splitting);
        assert_eq!(loaded.overall_progress, 25.0);
        assert_eq!(loaded.stage_progress, 50.0);

        // Clear checkpoint
        manager.clear_checkpoint().await.unwrap();
        let loaded = manager.load_checkpoint().await.unwrap();
        assert!(loaded.is_none());
    }

    #[test]
    fn test_pipeline_stage_methods() {
        assert!(PipelineStage::Completed.is_completed());
        assert!(!PipelineStage::Splitting.is_completed());

        assert!(PipelineStage::Failed {
            stage: "test".to_string(),
            error: "error".to_string()
        }.is_failed());
        assert!(!PipelineStage::Splitting.is_failed());

        assert!(PipelineStage::Splitting.can_resume());
        assert!(PipelineStage::Transcribing.can_resume());
        assert!(!PipelineStage::NotStarted.can_resume());
        assert!(!PipelineStage::Completed.can_resume());
    }
}