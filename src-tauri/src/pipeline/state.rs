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
