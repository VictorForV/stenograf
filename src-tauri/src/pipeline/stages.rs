use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PipelineEvent {
    StageStarted {
        stage: String,
        total: usize,
    },
    Progress {
        stage: String,
        current: usize,
        total: usize,
        percent: f32,
    },
    ChunkCompleted {
        index: usize,
        path: String,
    },
    StageCompleted {
        stage: String,
    },
    PipelineCompleted {
        output_path: String,
    },
    Error {
        stage: String,
        error: String,
    },
    Info {
        message: String,
    },
    Warning {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionFile {
    pub path: PathBuf,
    pub content: String,
    pub start_time: f64,
    pub end_time: f64,
}
