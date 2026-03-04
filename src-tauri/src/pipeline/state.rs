use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", content = "data")]
pub enum PipelineState {
    Idle,
    Running {
        current_stage: String,
        progress: f32,
    },
    Completed {
        output_path: String,
    },
    Failed {
        stage: String,
        error: String,
    },
}

impl Default for PipelineState {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineStateManager {
    current_state: PipelineState,
    stage_progress: HashMap<String, f32>,
    start_time: Option<chrono::DateTime<chrono::Utc>>,
    end_time: Option<chrono::DateTime<chrono::Utc>>,
}

impl PipelineStateManager {
    pub fn new() -> Self {
        Self {
            current_state: PipelineState::Idle,
            stage_progress: HashMap::new(),
            start_time: None,
            end_time: None,
        }
    }

    pub fn start_pipeline(&mut self) {
        self.current_state = PipelineState::Running {
            current_stage: "initializing".to_string(),
            progress: 0.0,
        };
        self.start_time = Some(chrono::Utc::now());
        self.stage_progress.clear();
    }

    pub fn update_stage(&mut self, stage: &str, progress: f32) {
        self.stage_progress.insert(stage.to_string(), progress);
        self.current_state = PipelineState::Running {
            current_stage: stage.to_string(),
            progress,
        };
    }

    pub fn complete_pipeline(&mut self, output_path: String) {
        self.current_state = PipelineState::Completed { output_path };
        self.end_time = Some(chrono::Utc::now());
    }

    pub fn fail_pipeline(&mut self, stage: String, error: String) {
        self.current_state = PipelineState::Failed { stage, error };
        self.end_time = Some(chrono::Utc::now());
    }

    pub fn get_current_state(&self) -> &PipelineState {
        &self.current_state
    }

    pub fn get_stage_progress(&self, stage: &str) -> Option<f32> {
        self.stage_progress.get(stage).copied()
    }

    pub fn get_overall_progress(&self) -> f32 {
        if self.stage_progress.is_empty() {
            return 0.0;
        }

        let sum: f32 = self.stage_progress.values().sum();
        sum / self.stage_progress.len() as f32
    }

    pub fn get_duration(&self) -> Option<chrono::Duration> {
        match (self.start_time, self.end_time) {
            (Some(start), Some(end)) => Some(end - start),
            (Some(start), None) => Some(chrono::Utc::now() - start),
            _ => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.current_state, PipelineState::Running { .. })
    }

    pub fn is_completed(&self) -> bool {
        matches!(self.current_state, PipelineState::Completed { .. })
    }

    pub fn is_failed(&self) -> bool {
        matches!(self.current_state, PipelineState::Failed { .. })
    }

    pub fn reset(&mut self) {
        self.current_state = PipelineState::Idle;
        self.stage_progress.clear();
        self.start_time = None;
        self.end_time = None;
    }
}

impl Default for PipelineStateManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_state_is_idle() {
        let mgr = PipelineStateManager::new();
        assert!(!mgr.is_running());
        assert!(!mgr.is_completed());
        assert!(!mgr.is_failed());
    }

    #[test]
    fn test_start_pipeline() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        assert!(mgr.is_running());
        assert!(!mgr.is_completed());
        assert!(!mgr.is_failed());
    }

    #[test]
    fn test_update_stage() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        mgr.update_stage("splitting", 0.5);
        assert!(mgr.is_running());
        assert_eq!(mgr.get_stage_progress("splitting"), Some(0.5));
        assert_eq!(mgr.get_stage_progress("nonexistent"), None);
    }

    #[test]
    fn test_complete_pipeline() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        mgr.complete_pipeline("/output/path".to_string());
        assert!(mgr.is_completed());
        assert!(!mgr.is_running());
    }

    #[test]
    fn test_fail_pipeline() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        mgr.fail_pipeline("transcription".to_string(), "API error".to_string());
        assert!(mgr.is_failed());
        assert!(!mgr.is_running());
    }

    #[test]
    fn test_overall_progress_empty() {
        let mgr = PipelineStateManager::new();
        assert_eq!(mgr.get_overall_progress(), 0.0);
    }

    #[test]
    fn test_overall_progress_multiple_stages() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        mgr.update_stage("split", 1.0);
        mgr.update_stage("transcribe", 0.5);
        let progress = mgr.get_overall_progress();
        assert!((progress - 0.75).abs() < 0.001);
    }

    #[test]
    fn test_reset() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        mgr.update_stage("split", 1.0);
        mgr.reset();
        assert!(!mgr.is_running());
        assert_eq!(mgr.get_overall_progress(), 0.0);
        assert_eq!(mgr.get_stage_progress("split"), None);
    }

    #[test]
    fn test_get_duration_not_started() {
        let mgr = PipelineStateManager::new();
        assert!(mgr.get_duration().is_none());
    }

    #[test]
    fn test_get_duration_completed() {
        let mut mgr = PipelineStateManager::new();
        mgr.start_pipeline();
        mgr.complete_pipeline("out".to_string());
        let dur = mgr.get_duration();
        assert!(dur.is_some());
    }
}
