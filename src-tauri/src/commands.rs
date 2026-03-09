use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{async_runtime, Window};
use tokio::sync::{mpsc, Mutex};

use crate::audio::{AudioProcessor, ProcessingOptions};
use crate::ffmpeg::FFmpegManager;
use crate::merger::{FileFormat, MergeOptions, TranscriptionMerger};
use crate::pipeline::{
    PipelineConfig, PipelineEvent, PipelineState, PipelineStateManager, TranscriptionPipeline,
};
use crate::local_server::LocalServerClient;
use crate::provider::{ProviderId, ProviderHealth};
use crate::security::SecureStorage;
use tokio::fs;

#[derive(Debug, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub duration: String,
    pub size: String,
    pub path: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProcessingProgress {
    pub progress: f32,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PipelineStageEvent {
    pub stage: String,
    pub status: String, // "started" | "completed" | "error"
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TranscriptionSegmentEvent {
    pub index: usize,
    pub total: usize,
    pub status: String, // "started" | "completed" | "error"
    pub text_length: usize,
    pub segment_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageUpdateEvent {
    pub total_tokens: u32,
    pub estimated_cost_usd: f64,
    pub chunks_completed: usize,
    pub chunks_total: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProcessingResult {
    pub success: bool,
    pub output_files: Vec<String>,
    pub message: String,
    pub segments: Vec<SegmentInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SegmentInfo {
    pub path: String,
    pub duration: String,
    pub start_time: f64,
    pub chunk_number: usize,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineRequest {
    pub file_path: String,
    pub config: PipelineConfig,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ApiKeyStatus {
    pub stored: bool,
    pub valid: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PipelineStatus {
    pub state: PipelineState,
    pub overall_progress: f32,
}

// Global state for merged transcription
lazy_static::lazy_static! {
    static ref MERGED_TRANSCRIPTION: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    static ref PIPELINE_STATE: Arc<Mutex<PipelineStateManager>> = Arc::new(Mutex::new(PipelineStateManager::new()));
}

#[tauri::command]
pub async fn get_file_info(window: Window, path: String) -> Result<FileInfo, String> {
    println!("Getting file info for path: {}", path);
    let file_path = Path::new(&path);

    if !file_path.exists() {
        println!("File does not exist: {}", path);
        return Err(format!("File does not exist: {}", path));
    }

    let metadata = std::fs::metadata(&path).map_err(|e| {
        println!("Failed to get metadata: {}", e);
        format!("Failed to get metadata: {}", e)
    })?;

    let file_name = file_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    let size = format_file_size(metadata.len());

    // Get duration using FFmpeg
    println!("Attempting to get duration with FFmpeg");
    let duration = match FFmpegManager::new() {
        Ok(ffmpeg_manager) => {
            println!("FFmpegManager created successfully");
            // First ensure FFmpeg is available with progress
            match ffmpeg_manager
                .ensure_ffmpeg_available_with_progress(Some(window.clone()))
                .await
            {
                Ok(_) => match ffmpeg_manager.get_file_info(&path).await {
                    Ok((duration_str, _)) => {
                        println!("Successfully got duration: {}", duration_str);
                        duration_str
                    }
                    Err(e) => {
                        println!("Failed to get duration: {}", e);
                        "Unknown".to_string()
                    }
                },
                Err(e) => {
                    println!("Failed to ensure FFmpeg available: {}", e);
                    "Unknown".to_string()
                }
            }
        }
        Err(e) => {
            println!("Failed to create FFmpegManager: {}", e);
            "Unknown".to_string()
        }
    };

    Ok(FileInfo {
        name: file_name,
        duration,
        size,
        path: path.clone(),
    })
}

#[tauri::command]
pub async fn start_audio_processing(
    window: Window,
    file_path: String,
    max_duration: u32,
    use_silence_detection: bool,
) -> Result<ProcessingResult, String> {
    let options = ProcessingOptions {
        max_duration_seconds: max_duration,
        use_silence_detection,
        output_format: "mp3".to_string(),
    };

    let processor = AudioProcessor::new().map_err(|e| e.to_string())?;
    processor.initialize().await.map_err(|e| e.to_string())?;

    let progress_callback = {
        let window = window.clone();
        move |progress: f32, message: String| {
            let _ = window.emit(
                "processing-progress",
                ProcessingProgress { progress, message },
            );
        }
    };

    match processor
        .process_audio_file(&file_path, options, progress_callback)
        .await
    {
        Ok(chunks) => {
            let output_files: Vec<String> = chunks
                .iter()
                .map(|chunk| chunk.path.to_string_lossy().to_string())
                .collect();

            let segments: Vec<SegmentInfo> = chunks
                .iter()
                .map(|chunk| SegmentInfo {
                    path: chunk.path.to_string_lossy().to_string(),
                    duration: format!("{:.1}s", chunk.duration),
                    start_time: chunk.start_time,
                    chunk_number: chunk.chunk_number,
                })
                .collect();

            let result = ProcessingResult {
                success: true,
                output_files,
                segments,
                message: format!("Successfully created {} audio chunks", chunks.len()),
            };

            let _ = window.emit("processing-complete", &result);
            Ok(result)
        }
        Err(e) => {
            let result = ProcessingResult {
                success: false,
                output_files: vec![],
                segments: vec![],
                message: format!("Processing failed: {}", e),
            };

            let _ = window.emit("processing-complete", &result);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn start_transcription_pipeline(
    window: Window,
    request: PipelineRequest,
) -> Result<String, String> {
    let file_path = PathBuf::from(&request.file_path);

    if !file_path.exists() {
        return Err("Указанный файл не найден".to_string());
    }

    let mut config = request.config;

    if config.api_key.is_none() {
        let storage = SecureStorage::new();
        match storage.retrieve_api_key().await {
            Ok(key) => config.api_key = Some(key),
            Err(_) => {
                return Err("Укажите API ключ Gemini перед запуском конвейера".to_string());
            }
        }
    }

    {
        let mut state = PIPELINE_STATE.lock().await;
        if state.is_running() {
            return Err("Конвейер уже выполняется".to_string());
        }
        state.start_pipeline();
    }

    let (event_tx, mut event_rx) = mpsc::channel(64);
    let event_window = window.clone();
    let state_for_events = PIPELINE_STATE.clone();

    async_runtime::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            {
                let mut state = state_for_events.lock().await;
                match &event {
                    PipelineEvent::StageStarted { stage, .. } => state.update_stage(stage, 0.0),
                    PipelineEvent::Progress { stage, percent, .. } => {
                        state.update_stage(stage, *percent);
                    }
                    PipelineEvent::StageCompleted { stage } => state.update_stage(stage, 100.0),
                    PipelineEvent::PipelineCompleted { output_path } => {
                        state.complete_pipeline(output_path.clone())
                    }
                    PipelineEvent::Error { stage, error } => {
                        state.fail_pipeline(stage.clone(), error.clone())
                    }
                    PipelineEvent::UsageUpdate {
                        total_tokens,
                        estimated_cost_usd,
                        chunks_completed,
                        chunks_total,
                    } => {
                        let _ = event_window.emit(
                            "transcription-usage-update",
                            UsageUpdateEvent {
                                total_tokens: *total_tokens,
                                estimated_cost_usd: *estimated_cost_usd,
                                chunks_completed: *chunks_completed,
                                chunks_total: *chunks_total,
                            },
                        );
                    }
                    _ => {}
                }
            }

            let _ = event_window.emit("pipeline-event", &event);
        }
    });

    let pipeline_input = file_path.clone();
    let state_for_task = PIPELINE_STATE.clone();
    let error_sender = event_tx.clone();
    let error_window = window.clone();

    async_runtime::spawn(async move {
        let pipeline = TranscriptionPipeline::new();
        if let Err(err) = pipeline.execute(&pipeline_input, config, event_tx).await {
            let event = PipelineEvent::Error {
                stage: "pipeline".to_string(),
                error: err.to_string(),
            };

            {
                let mut state = state_for_task.lock().await;
                state.fail_pipeline("pipeline".to_string(), err.to_string());
            }

            if let Err(send_err) = error_sender.send(event.clone()).await {
                log::warn!("Failed to send pipeline error event: {}", send_err);
                let _ = error_window.emit("pipeline-event", &event);
            }
        }
    });

    Ok("Конвейер запущен".to_string())
}

#[tauri::command]
pub async fn get_pipeline_status() -> Result<PipelineStatus, String> {
    let state = PIPELINE_STATE.lock().await;
    Ok(PipelineStatus {
        state: state.get_current_state().clone(),
        overall_progress: state.get_overall_progress(),
    })
}

#[tauri::command]
pub async fn save_api_key(api_key: String) -> Result<(), String> {
    let storage = SecureStorage::new();
    storage
        .update_api_key(&api_key)
        .await
        .map_err(|e| format!("Не удалось сохранить ключ: {}", e))
}

#[tauri::command]
pub async fn remove_api_key() -> Result<(), String> {
    let storage = SecureStorage::new();
    storage
        .delete_api_key()
        .await
        .map_err(|e| format!("Не удалось удалить ключ: {}", e))
}

#[tauri::command]
pub async fn get_api_key_status() -> Result<ApiKeyStatus, String> {
    let storage = SecureStorage::new();
    let stored = storage.has_api_key().await;
    let valid = if stored {
        storage.validate_stored_key().await.unwrap_or(false)
    } else {
        false
    };

    Ok(ApiKeyStatus { stored, valid })
}

#[tauri::command]
pub async fn save_provider_api_key(provider: ProviderId, api_key: String) -> Result<(), String> {
    let storage = SecureStorage::new();
    if !storage.validate_provider_key_format(provider, &api_key) {
        return Err("Invalid API key format".to_string());
    }
    storage
        .store_provider_key(provider, &api_key)
        .await
        .map_err(|e| format!("Failed to save key: {}", e))
}

#[tauri::command]
pub async fn remove_provider_api_key(provider: ProviderId) -> Result<(), String> {
    let storage = SecureStorage::new();
    storage
        .delete_provider_key(provider)
        .await
        .map_err(|e| format!("Failed to remove key: {}", e))
}

#[tauri::command]
pub async fn get_provider_api_key_status(provider: ProviderId) -> Result<ApiKeyStatus, String> {
    let storage = SecureStorage::new();
    let stored = storage.has_provider_key(provider).await;
    let valid = if stored {
        match storage.retrieve_provider_key(provider).await {
            Ok(key) => storage.validate_provider_key_format(provider, &key),
            Err(_) => false,
        }
    } else {
        false
    };
    Ok(ApiKeyStatus { stored, valid })
}

#[tauri::command]
pub async fn merge_transcriptions(
    files: Vec<String>,
    output_format: String,
) -> Result<String, String> {
    if files.is_empty() {
        return Err("No transcription files provided".to_string());
    }

    let format = match output_format.to_lowercase().as_str() {
        "srt" => FileFormat::Srt,
        "md" | "markdown" => FileFormat::Markdown,
        _ => FileFormat::Txt,
    };

    let options = MergeOptions {
        output_format: format,
        time_offset_seconds: 0.0,
        remove_timestamps: false,
        add_file_markers: true,
    };

    let mut merger = TranscriptionMerger::new(options);

    match merger.add_files(files.clone()).await {
        Ok(_) => {
            match merger.merge().await {
                Ok(merged_content) => {
                    // Store the merged content globally
                    let mut global_transcription = MERGED_TRANSCRIPTION.lock().await;
                    *global_transcription = Some(merged_content.clone());

                    Ok(format!(
                        "Successfully merged {} files ({} segments) into {} format",
                        merger.get_file_count(),
                        merger.get_total_segments(),
                        output_format
                    ))
                }
                Err(e) => Err(format!("Failed to merge transcriptions: {}", e)),
            }
        }
        Err(e) => Err(format!("Failed to load transcription files: {}", e)),
    }
}

#[tauri::command]
pub async fn export_merged_transcription(
    output_path: String,
    file_name: String,
    output_format: String,
    timecode_format: String,
    custom_timecode_format: Option<String>,
    include_extended_info: bool,
) -> Result<serde_json::Value, String> {
    let global_transcription = MERGED_TRANSCRIPTION.lock().await;

    if let Some(content) = global_transcription.as_ref() {
        // Build full file path
        let extension = match output_format.as_str() {
            "srt" => "srt",
            "md" => "md",
            _ => "txt",
        };

        let known_extensions = ["txt", "srt", "md"];
        let file_name_with_ext = if file_name
            .rsplit('.')
            .next()
            .map(|ext| known_extensions.contains(&ext))
            .unwrap_or(false)
        {
            file_name.clone()
        } else {
            format!("{}.{}", file_name, extension)
        };

        let output_file = std::path::Path::new(&output_path).join(&file_name_with_ext);

        // Process content based on options
        let processed_content = process_transcription_content(
            content,
            &timecode_format,
            custom_timecode_format.as_deref(),
            include_extended_info,
        )?;

        // Write the processed content to file
        std::fs::write(&output_file, &processed_content)
            .map_err(|e| format!("Failed to write file: {}", e))?;

        let file_path = output_file.to_string_lossy().to_string();
        println!("Exported transcription to: {}", file_path);

        Ok(serde_json::json!({
            "path": file_path,
            "size": processed_content.len(),
            "message": format!("Successfully exported {} characters to file", processed_content.len())
        }))
    } else {
        Err("No merged transcription available. Please merge transcriptions first.".to_string())
    }
}

#[tauri::command]
pub async fn open_folder(path: String) -> Result<(), String> {
    println!("Opening folder: {}", path);

    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err("Path does not exist".to_string());
    }
    if !p.is_dir() {
        return Err("Path is not a directory".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {}", e))?;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Use explorer.exe directly to avoid cmd.exe shell metacharacter injection
        // (&, |, ^, etc. in folder names would be interpreted by cmd /c)
        std::process::Command::new("explorer.exe")
            .arg(&path)
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .spawn()
            .map_err(|e| format!("Failed to open folder: {}", e))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {}", e))?;
    }

    Ok(())
}

#[tauri::command]
pub async fn read_text_file(path: String) -> Result<String, String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("File does not exist: {}", path));
    }
    if !p.is_file() {
        return Err(format!("Path is not a file: {}", path));
    }
    // Only allow reading transcription-related file types
    match p.extension().and_then(|e| e.to_str()) {
        Some("txt") | Some("srt") | Some("md") => {}
        _ => return Err("Only .txt, .srt, and .md files are allowed".to_string()),
    }
    fs::read_to_string(&path)
        .await
        .map_err(|e| format!("Failed to read file: {}", e))
}

fn process_transcription_content(
    content: &str,
    timecode_format: &str,
    custom_format: Option<&str>,
    include_extended_info: bool,
) -> Result<String, String> {
    use regex::Regex;

    // Parse and process each line of the transcription
    let mut processed_lines = Vec::new();

    // Compile regexes once before the loop (performance fix)
    // Timestamp capture group supports: HH:MM:SS.mmm, HH:MM:SS, MM:SS.mmm, MM:SS, bare seconds, bare seconds.mmm

    // Format 1: [timecode] [something] [maybe_another_timecode] text
    // This handles cases like: [00:01:23.456] [filename] [00:00] text
    let re_complex = Regex::new(
        r"^\[(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)\]\s*\[([^\]]+)\]\s*(?:\[([^\]]+)\]\s*)?(.*)$",
    )
    .map_err(|e| format!("Regex error: {}", e))?;

    // Format 2: [timecode] [something] text (two brackets)
    let re_with_file =
        Regex::new(r"^\[(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)\]\s*\[([^\]]+)\]\s*(.*)$")
            .map_err(|e| format!("Regex error: {}", e))?;

    // Format 3: [timecode] text (simple format)
    let re_simple = Regex::new(r"^\[(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)\]\s*(.*)$")
        .map_err(|e| format!("Regex error: {}", e))?;

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            processed_lines.push(String::new());
            continue;
        }

        if let Some(captures) = re_complex.captures(line) {
            // Format: [timecode] [info1] [info2] text or [timecode] [info1] text
            let current_timecode = captures.get(1).unwrap().as_str();
            let info1 = captures.get(2).unwrap().as_str();
            let info2 = captures.get(3).map(|m| m.as_str());
            let text = captures.get(4).unwrap().as_str();

            // Convert timecode to requested format
            let formatted_timecode =
                convert_timecode(current_timecode, timecode_format, custom_format)?;

            // Build the line based on extended info option
            let processed_line = if include_extended_info {
                // Include extended info
                if let Some(info2_val) = info2 {
                    format!(
                        "[{}] [{} {}] {}",
                        formatted_timecode, info1, info2_val, text
                    )
                } else {
                    format!("[{}] [{}] {}", formatted_timecode, info1, text)
                }
            } else {
                // Remove all extra info - user doesn't want extended info
                format!("[{}] {}", formatted_timecode, text)
            };

            processed_lines.push(processed_line);
        } else if let Some(captures) = re_with_file.captures(line) {
            // Format: [timecode] [info] text
            let current_timecode = captures.get(1).unwrap().as_str();
            let info = captures.get(2).unwrap().as_str();
            let text = captures.get(3).unwrap().as_str();

            // Convert timecode to requested format
            let formatted_timecode =
                convert_timecode(current_timecode, timecode_format, custom_format)?;

            // Build the line based on extended info option
            let processed_line = if include_extended_info {
                format!("[{}] [{}] {}", formatted_timecode, info, text)
            } else {
                // Remove extra info
                format!("[{}] {}", formatted_timecode, text)
            };

            processed_lines.push(processed_line);
        } else if let Some(captures) = re_simple.captures(line) {
            // Format: [timecode] text
            let current_timecode = captures.get(1).unwrap().as_str();
            let text = captures.get(2).unwrap().as_str();

            // Convert timecode to requested format
            let formatted_timecode =
                convert_timecode(current_timecode, timecode_format, custom_format)?;

            // Simple format
            let processed_line = format!("[{}] {}", formatted_timecode, text);
            processed_lines.push(processed_line);
        } else {
            // If line doesn't match expected format, keep as is
            processed_lines.push(line.to_string());
        }
    }

    Ok(processed_lines.join("\n"))
}

fn convert_timecode(
    timecode: &str,
    target_format: &str,
    custom_format: Option<&str>,
) -> Result<String, String> {
    let total_seconds = parse_timecode_to_seconds(timecode)?;
    let total_millis = (total_seconds * 1000.0).round() as i64;
    let hours = total_millis / 3_600_000;
    let minutes = (total_millis % 3_600_000) / 60_000;
    let secs = (total_millis % 60_000) / 1000;
    let millis = total_millis % 1000;

    match target_format {
        "hms" => Ok(format!("{:02}:{:02}:{:02}", hours, minutes, secs)),
        "hms_ms" => Ok(format!("{:02}:{:02}:{:02}.{:03}", hours, minutes, secs, millis)),
        "seconds" => Ok(format!("{}", total_millis / 1000)),
        "seconds_ms" => Ok(format!("{:.3}", total_seconds)),
        "custom" => {
            if let Some(custom_fmt) = custom_format {
                let result = custom_fmt
                    .replace("HH", &format!("{:02}", hours))
                    .replace("MM", &format!("{:02}", minutes))
                    .replace("SS", &format!("{:02}", secs))
                    .replace("MS", &format!("{:03}", millis));
                Ok(result)
            } else {
                Err("Custom format specified but no format provided".to_string())
            }
        }
        _ => Ok(timecode.to_string()),
    }
}

fn parse_timecode_to_seconds(timecode: &str) -> Result<f64, String> {
    let parts: Vec<&str> = timecode.split(':').collect();

    match parts.len() {
        2 => {
            // MM:SS or MM:SS.mmm
            let minutes: f64 = parts[0].parse().map_err(|_| "Invalid minutes".to_string())?;
            let seconds: f64 = parts[1].parse().map_err(|_| "Invalid seconds".to_string())?;
            Ok(minutes * 60.0 + seconds)
        }
        3 => {
            // HH:MM:SS or HH:MM:SS.mmm
            let hours: f64 = parts[0].parse().map_err(|_| "Invalid hours".to_string())?;
            let minutes: f64 = parts[1].parse().map_err(|_| "Invalid minutes".to_string())?;
            let seconds: f64 = parts[2].parse().map_err(|_| "Invalid seconds".to_string())?;
            Ok(hours * 3600.0 + minutes * 60.0 + seconds)
        }
        1 => {
            // Just seconds, possibly with decimal
            let seconds: f64 = parts[0].parse().map_err(|_| "Invalid seconds".to_string())?;
            Ok(seconds)
        }
        _ => Err(format!("Unsupported timecode format: {}", timecode)),
    }
}

fn format_file_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    const THRESHOLD: u64 = 1024;

    if bytes == 0 {
        return "0 B".to_string();
    }

    let mut size = bytes as f64;
    let mut unit_index = 0;

    while size >= THRESHOLD as f64 && unit_index < UNITS.len() - 1 {
        size /= THRESHOLD as f64;
        unit_index += 1;
    }

    format!("{:.1} {}", size, UNITS[unit_index])
}

// ========== NEW STEPWISE PIPELINE COMMANDS ==========

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscribeSegmentsRequest {
    pub segments: Vec<SegmentInfo>,
    pub model: String,
    pub language: String,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub temperature: f32,
    pub diarization_mode: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FailedSegment {
    pub index: usize,
    pub error: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscribeSegmentsResponse {
    pub success: bool,
    pub transcriptions: Vec<TranscriptionResult>,
    pub message: String,
    pub failed_segments: Vec<FailedSegment>,
    pub total_segments: usize,
    pub usage_summary: Option<crate::gemini::models::UsageSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionResult {
    pub path: String,
    pub text: String,
    pub segment_index: usize,
    pub start_time: f64,
    pub confidence: f32,
    pub tokens_used: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PreviewMergedRequest {
    pub transcription_files: Vec<TranscriptionResult>,
    pub output_format: String,
    pub timecode_format: String,
    pub include_extended_info: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PreviewMergedResponse {
    pub success: bool,
    pub preview: String,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FullPipelineRequest {
    pub file_path: String,
    // Provider selection
    #[serde(default = "default_provider")]
    pub provider: ProviderId,
    #[serde(default)]
    pub local_server_url: Option<String>,
    // Existing fields
    pub max_duration: u64,
    pub use_silence_detection: bool,
    pub model: String,
    pub language: String,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub temperature: f32,
    pub diarization_mode: String,
    pub output_format: String,
    pub timecode_format: String,
    pub include_extended_info: bool,
    pub output_path: String,
    pub file_name: String,
}

fn default_provider() -> ProviderId {
    ProviderId::GeminiCloud
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FullPipelineResponse {
    pub success: bool,
    pub segments: Vec<SegmentInfo>,
    pub transcriptions: Vec<TranscriptionResult>,
    pub final_output: String,
    pub message: String,
    pub usage_summary: Option<crate::gemini::models::UsageSummary>,
}

#[tauri::command]
pub async fn transcribe_segments(
    window: Window,
    request: TranscribeSegmentsRequest,
) -> Result<TranscribeSegmentsResponse, String> {
    use crate::gemini::{GeminiClient, GeminiModel};
    use crate::gemini::models::{Language, PunctuationMode, OutputFormat};
    use crate::gemini::transcription::{DiarizationMode, TranscriptionEngine, TranscriptionOptions};

    println!("Starting transcription for {} segments", request.segments.len());

    // Get API key
    let secure_storage = SecureStorage::new();
    let api_key = secure_storage
        .retrieve_api_key()
        .await
        .map_err(|e| format!("Failed to get API key: {}", e))?;

    // Parse model
    let model = GeminiModel::from_id(request.model.as_str());

    // Parse language
    let language = match request.language.as_str() {
        "auto" => Language::Auto,
        "ru" => Language::Russian,
        "en" => Language::English,
        custom => Language::Custom(custom.to_string()),
    };

    // Create Gemini client (clone model so we can use it for pricing later)
    let client = GeminiClient::new(api_key, model.clone())
        .await
        .map_err(|e| format!("Failed to create Gemini client: {}", e))?;

    // Create transcription engine
    let options = TranscriptionOptions {
        language,
        include_timestamps: request.include_timestamps,
        speaker_diarization: request.speaker_diarization,
        diarization_mode: DiarizationMode::from_str(&request.diarization_mode),
        punctuation_mode: PunctuationMode::Auto,
        output_format: OutputFormat::PlainText,
        temperature: request.temperature.clamp(0.0, 2.0),
        context_window: 500,
    };

    let engine = TranscriptionEngine::new(client, options);

    #[cfg(debug_assertions)]
    let engine = {
        let debug_dir = request.segments.first().and_then(|seg| {
            let seg_path = std::path::Path::new(&seg.path);
            let parent = seg_path.parent()?;
            let grandparent = parent.parent()?;
            let dir_name = parent.file_name()?.to_string_lossy();
            let base = dir_name.trim_end_matches("_segments").trim_end_matches("_transcription");
            let debug_path = grandparent.join(format!("{}_pipeline", base));
            match crate::gemini::debug_dump::create_debug_dir(&debug_path) {
                Ok(p) => Some(p),
                Err(e) => {
                    log::warn!("Failed to create debug dir: {}", e);
                    None
                }
            }
        });
        engine.with_debug_dir(debug_dir)
    };

    let mut engine = engine;
    let mut transcriptions = Vec::new();
    let mut failed_segments: Vec<FailedSegment> = Vec::new();
    let total_segments = request.segments.len();
    let mut total_prompt_tokens: u32 = 0;
    let mut total_completion_tokens: u32 = 0;

    // Process each segment
    for (index, segment) in request.segments.iter().enumerate() {
        // Emit progress
        let _ = window.emit(
            "processing-progress",
            ProcessingProgress {
                progress: (index as f32 / request.segments.len() as f32) * 100.0,
                message: format!("Транскрибирование сегмента {} из {}", index + 1, request.segments.len()),
            },
        );

        // Parse segment duration from string (format like "1800.0s")
        let duration = match segment.duration.trim_end_matches('s').parse::<f64>() {
            Ok(value) => value,
            Err(e) => {
                let error = format!("Invalid segment duration '{}': {}", segment.duration, e);
                log::warn!("Skipping segment {}: {}", index, error);
                failed_segments.push(FailedSegment { index, error });
                continue;
            }
        };

        // Create audio chunk for processing
        let audio_chunk = crate::gemini::transcription::AudioChunk {
            path: PathBuf::from(&segment.path),
            index,
            start_time: segment.start_time,
            end_time: segment.start_time + duration,
            duration,
        };

        let segment_name = PathBuf::from(&segment.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("segment_{}", index + 1));

        let _ = window.emit(
            "transcription-segment-progress",
            TranscriptionSegmentEvent {
                index,
                total: total_segments,
                status: "started".to_string(),
                text_length: 0,
                segment_name: segment_name.clone(),
            },
        );

        match engine.process_chunk(&audio_chunk, |_progress| {}).await {
            Ok(result) => {
                let result_text_len = result.text.len();
                let result_tokens_used = result.tokens_used;
                let mut transcript_path = PathBuf::from(&segment.path);
                transcript_path.set_extension("txt");

                // Accumulate token usage from API-reported counts
                total_prompt_tokens += result.prompt_tokens;
                total_completion_tokens += result.completion_tokens;

                let write_result = async {
                    if let Some(parent) = transcript_path.parent() {
                        fs::create_dir_all(parent)
                            .await
                            .map_err(|e| format!("Failed to prepare transcription folder: {}", e))?;
                    }
                    fs::write(&transcript_path, result.text.as_bytes())
                        .await
                        .map_err(|e| format!("Failed to write transcription: {}", e))?;
                    Ok::<(), String>(())
                }.await;

                match write_result {
                    Ok(()) => {
                        transcriptions.push(TranscriptionResult {
                            path: transcript_path.to_string_lossy().to_string(),
                            text: result.text,
                            segment_index: index,
                            start_time: segment.start_time,
                            confidence: result.confidence,
                            tokens_used: result_tokens_used,
                        });
                        let _ = window.emit(
                            "transcription-segment-progress",
                            TranscriptionSegmentEvent {
                                index,
                                total: total_segments,
                                status: "completed".to_string(),
                                text_length: result_text_len,
                                segment_name: segment_name.clone(),
                            },
                        );

                        // Emit live usage update
                        let _ = window.emit(
                            "transcription-usage-update",
                            UsageUpdateEvent {
                                total_tokens: total_prompt_tokens + total_completion_tokens,
                                estimated_cost_usd: model.pricing().estimate_cost(total_prompt_tokens, total_completion_tokens),
                                chunks_completed: transcriptions.len(),
                                chunks_total: total_segments,
                            },
                        );
                    }
                    Err(e) => {
                        // Write failures indicate persistent filesystem issues (full disk,
                        // read-only path, etc.). Return an error to abort the pipeline and
                        // prevent merge/export from proceeding with incomplete transcriptions.
                        return Err(format!(
                            "Segment {} transcribed but failed to save: {}",
                            index, e
                        ));
                    }
                }
            }
            Err(e) => {
                let error_msg = format!("Failed to transcribe segment {}: {}", index, e);
                log::warn!("{}", error_msg);
                println!("TRANSCRIPTION ERROR: {}", error_msg);
                failed_segments.push(FailedSegment {
                    index,
                    error: e.to_string(),
                });
                let _ = window.emit(
                    "transcription-segment-progress",
                    TranscriptionSegmentEvent {
                        index,
                        total: total_segments,
                        status: format!("error: {}", e),
                        text_length: 0,
                        segment_name: segment_name.clone(),
                    },
                );
            }
        }
    }

    let transcriptions_count = transcriptions.len();
    let has_failures = !failed_segments.is_empty();

    // Emit completion with message reflecting actual outcome
    let completion_message = if has_failures {
        format!(
            "Транскрибирование завершено с ошибками: {} из {} сегментов обработано",
            transcriptions_count, total_segments
        )
    } else {
        "Транскрибирование завершено".to_string()
    };
    let _ = window.emit(
        "processing-progress",
        ProcessingProgress {
            progress: 100.0,
            message: completion_message,
        },
    );
    let message = if has_failures {
        format!(
            "Transcribed {} of {} segments ({} failed)",
            transcriptions_count, total_segments, failed_segments.len()
        )
    } else {
        format!("Successfully transcribed {} segments", transcriptions_count)
    };

    let usage_summary = if total_prompt_tokens + total_completion_tokens > 0 {
        let total = total_prompt_tokens + total_completion_tokens;
        Some(crate::gemini::models::UsageSummary {
            prompt_tokens: total_prompt_tokens,
            completion_tokens: total_completion_tokens,
            total_tokens: total,
            estimated_cost_usd: model.pricing().estimate_cost(total_prompt_tokens, total_completion_tokens),
        })
    } else {
        None
    };

    Ok(TranscribeSegmentsResponse {
        success: !has_failures,
        transcriptions,
        message,
        failed_segments,
        total_segments,
        usage_summary,
    })
}

#[tauri::command]
pub async fn preview_merged_transcription(
    request: PreviewMergedRequest,
) -> Result<PreviewMergedResponse, String> {
    // Create a preview of what the merged transcription would look like
    let mut preview_lines = Vec::new();

    // Sort transcriptions by start time
    let mut sorted_transcriptions = request.transcription_files.clone();
    sorted_transcriptions.sort_by(|a, b| a.start_time.partial_cmp(&b.start_time).unwrap_or(std::cmp::Ordering::Equal));

    for transcription in sorted_transcriptions {
        // Format based on requested options
        let formatted_time = match request.timecode_format.as_str() {
            "hms" => {
                let hours = (transcription.start_time as u64) / 3600;
                let minutes = ((transcription.start_time as u64) % 3600) / 60;
                let seconds = (transcription.start_time as u64) % 60;
                format!("{:02}:{:02}:{:02}", hours, minutes, seconds)
            }
            "seconds" => {
                format!("{}", transcription.start_time as u64)
            }
            _ => {
                let minutes = ((transcription.start_time as u64) % 3600) / 60;
                let seconds = (transcription.start_time as u64) % 60;
                format!("{:02}:{:02}", minutes, seconds)
            }
        };

        let line = if request.include_extended_info {
            format!("[{}] [segment_{}] {}", formatted_time, transcription.segment_index, transcription.text)
        } else {
            format!("[{}] {}", formatted_time, transcription.text)
        };

        preview_lines.push(line);
    }

    let preview = preview_lines.join("\n");

    // Limit preview to first 2000 characters for UI
    let truncated_preview = if preview.len() > 2000 {
        let mut end = 2000;
        while !preview.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        format!("{}...\n\n[Предпросмотр ограничен первыми 2000 символами]", &preview[..end])
    } else {
        preview
    };

    Ok(PreviewMergedResponse {
        success: true,
        preview: truncated_preview,
        message: format!("Preview generated for {} transcriptions", request.transcription_files.len()),
    })
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RestoreStateResponse {
    pub success: bool,
    pub segments: Vec<SegmentInfo>,
    pub transcriptions: Vec<TranscriptionResult>,
    pub working_directory: String,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PipelineSettingsData {
    pub stages: PipelineStagesSettings,
    pub max_chunk_duration: u64,
    pub use_silence_detection: bool,
    pub model: String,
    pub language: String,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub temperature: f32,
    pub diarization_mode: String,
    pub context_window: usize,
    pub output_format: String,
    pub timecode_format: String,
    pub include_extended_info: bool,
    pub use_cache: bool,
    pub auto_cleanup: bool,
    pub save_intermediate: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PipelineStagesSettings {
    pub split: bool,
    pub transcribe: bool,
    pub merge: bool,
}

impl Default for PipelineSettingsData {
    fn default() -> Self {
        Self {
            stages: PipelineStagesSettings {
                split: true,
                transcribe: true,
                merge: true,
            },
            max_chunk_duration: 1800,
            use_silence_detection: true,
            model: "gemini-2.5-flash".to_string(),
            language: "auto".to_string(),
            include_timestamps: true,
            speaker_diarization: false,
            temperature: 0.0,
            diarization_mode: "universal".to_string(),
            context_window: 500,
            output_format: "txt".to_string(),
            timecode_format: "mm_ss".to_string(),
            include_extended_info: false,
            use_cache: true,
            auto_cleanup: false,
            save_intermediate: true,
        }
    }
}

#[tauri::command]
pub async fn get_pipeline_settings() -> Result<PipelineSettingsData, String> {
    Ok(PipelineSettingsData::default())
}

#[tauri::command]
pub fn settings_to_pipeline_config(settings: PipelineSettingsData, api_key: Option<String>) -> PipelineConfig {
    use crate::pipeline::PipelineConfig;
    use crate::pipeline::orchestrator::PipelineStages;

    PipelineConfig {
        stages: PipelineStages {
            split: settings.stages.split,
            transcribe: settings.stages.transcribe,
            merge: settings.stages.merge,
        },
        auto_cleanup: settings.auto_cleanup,
        save_intermediate: settings.save_intermediate,
        max_chunk_duration: settings.max_chunk_duration,
        output_format: settings.output_format,
        model: settings.model,
        api_key,
        use_silence_detection: settings.use_silence_detection,
        language: Some(settings.language),
        include_timestamps: settings.include_timestamps,
        speaker_diarization: settings.speaker_diarization,
        diarization_mode: Some(settings.diarization_mode),
        temperature: settings.temperature,
        context_window: settings.context_window,
        use_cache: settings.use_cache,
    }
}

#[tauri::command]
pub async fn restore_pipeline_state(
    file_path: String,
) -> Result<RestoreStateResponse, String> {
    use crate::storage::StorageManager;

    println!("Attempting to restore state for: {}", file_path);

    let input_path = PathBuf::from(&file_path);
    if !input_path.exists() {
        return Err("Input file not found".to_string());
    }

    let storage = StorageManager::new();

    let file_name = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown");

    let parent_dir = input_path.parent().unwrap_or(Path::new("."));
    let work_dir_transcription = parent_dir.join(format!("{}_transcription", file_name));
    let work_dir_segments = parent_dir.join(format!("{}_segments", file_name));

    let work_dir = if work_dir_transcription.exists() {
        work_dir_transcription
    } else if work_dir_segments.exists() {
        work_dir_segments
    } else {
        return Ok(RestoreStateResponse {
            success: false,
            segments: Vec::new(),
            transcriptions: Vec::new(),
            working_directory: String::new(),
            message: "No existing working directory found".to_string(),
        });
    };

    let chunks_dir = storage.get_chunks_directory(&work_dir).await;
    let transcriptions_dir = storage.get_transcriptions_directory(&work_dir).await;

    let mut segments = Vec::new();
    let mut transcriptions = Vec::new();

    let chunks_metadata = chunks_dir.join("chunks.json");
    if chunks_metadata.exists() {
        match fs::read_to_string(&chunks_metadata).await {
            Ok(content) => {
                #[derive(Deserialize)]
                struct StoredChunk {
                    path: PathBuf,
                    start_time: f64,
                    duration: f64,
                    index: usize,
                }

                if let Ok(stored_chunks) = serde_json::from_str::<Vec<StoredChunk>>(&content) {
                    for chunk in stored_chunks {
                        segments.push(SegmentInfo {
                            path: chunk.path.to_string_lossy().to_string(),
                            duration: format!("{:.1}s", chunk.duration),
                            start_time: chunk.start_time,
                            chunk_number: chunk.index,
                        });
                    }
                }
            }
            Err(e) => println!("Failed to read chunks metadata: {}", e),
        }
    }

    let transcriptions_metadata = transcriptions_dir.join("transcriptions.json");
    if transcriptions_metadata.exists() {
        match fs::read_to_string(&transcriptions_metadata).await {
            Ok(content) => {
                #[derive(Deserialize)]
                struct StoredTranscription {
                    path: PathBuf,
                    start_time: f64,
                    chunk_index: usize,
                }

                if let Ok(stored_trans) = serde_json::from_str::<Vec<StoredTranscription>>(&content) {
                    for trans in stored_trans {
                        let text = fs::read_to_string(&trans.path)
                            .await
                            .unwrap_or_else(|_| String::new());

                        transcriptions.push(TranscriptionResult {
                            path: trans.path.to_string_lossy().to_string(),
                            text,
                            segment_index: trans.chunk_index,
                            start_time: trans.start_time,
                            confidence: 1.0,
                            tokens_used: 0,
                        });
                    }
                }
            }
            Err(e) => println!("Failed to read transcriptions metadata: {}", e),
        }
    }

    let has_state = !segments.is_empty() || !transcriptions.is_empty();
    let segments_count = segments.len();
    let transcriptions_count = transcriptions.len();

    Ok(RestoreStateResponse {
        success: has_state,
        segments,
        transcriptions,
        working_directory: work_dir.to_string_lossy().to_string(),
        message: if has_state {
            format!("Restored {} segments and {} transcriptions", segments_count, transcriptions_count)
        } else {
            "No previous state found".to_string()
        },
    })
}

async fn run_local_server_pipeline(
    window: &Window,
    request: &FullPipelineRequest,
) -> Result<FullPipelineResponse, String> {
    let server_url = request.local_server_url.as_deref()
        .ok_or("Local Server URL is required")?;

    let storage = SecureStorage::new();
    let api_key = storage
        .retrieve_provider_key(ProviderId::LocalServer)
        .await
        .map_err(|e| format!("No Local Server API key: {}", e))?;

    let client = LocalServerClient::new(server_url, &api_key);
    let file_path = std::path::Path::new(&request.file_path);

    // Stage 1: Uploading
    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "uploading",
        "status": "started",
        "message": "Uploading file to server..."
    }));

    let job = client.create_job(file_path, request.speaker_diarization)
        .await
        .map_err(|e| format!("Failed to create job: {}", e))?;

    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "uploading",
        "status": "completed",
        "message": "File uploaded"
    }));

    // Stage 2: Transcribing (polling with retry on network errors)
    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "transcribing",
        "status": "started",
        "message": "Transcription in progress..."
    }));

    let mut consecutive_errors: u32 = 0;
    const MAX_CONSECUTIVE_ERRORS: u32 = 10;
    const JOB_DEADLINE_SECS: u64 = 7200; // 2 hours
    let polling_start = std::time::Instant::now();

    let _final_job = loop {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

        if polling_start.elapsed().as_secs() > JOB_DEADLINE_SECS {
            return Err(format!(
                "Transcription timed out after {} minutes. The job may still be running on the server.",
                JOB_DEADLINE_SECS / 60
            ));
        }

        let status = match client.get_job_status(&job.id).await {
            Ok(s) => {
                consecutive_errors = 0;
                s
            }
            Err(e) => {
                consecutive_errors += 1;
                log::warn!("Polling error ({}/{}): {}", consecutive_errors, MAX_CONSECUTIVE_ERRORS, e);
                if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    return Err(format!("Lost connection to server after {} retries: {}", MAX_CONSECUTIVE_ERRORS, e));
                }
                let _ = window.emit("processing-progress", serde_json::json!({
                    "progress": -1,
                    "message": format!("Connection issue, retrying ({}/{})...", consecutive_errors, MAX_CONSECUTIVE_ERRORS)
                }));
                continue;
            }
        };

        if let Some(progress) = status.progress {
            let _ = window.emit("processing-progress", serde_json::json!({
                "progress": (progress * 100.0) as u32,
                "message": format!("Transcription: {:.0}%", progress * 100.0)
            }));
        }

        match status.status.as_str() {
            "completed" => break status,
            "failed" => {
                let msg = status.error_message.unwrap_or_else(|| "Unknown error".to_string());
                return Err(format!("Transcription failed: {}", msg));
            }
            "cancelled" => {
                return Err("Transcription was cancelled".to_string());
            }
            _ => continue,
        }
    };

    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "transcribing",
        "status": "completed",
        "message": "Transcription complete"
    }));

    // Stage 3: Saving
    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "saving",
        "status": "started",
        "message": "Saving result..."
    }));

    let result = client.get_job_result(&job.id)
        .await
        .map_err(|e| format!("Failed to get result: {}", e))?;

    // Local provider always produces plain text — force .txt extension
    let output_dir = std::path::Path::new(&request.output_path);
    let base_name = request.file_name
        .rsplit_once('.')
        .filter(|(_, ext)| ["txt", "srt", "md"].contains(ext))
        .map(|(stem, _)| stem)
        .unwrap_or(&request.file_name);
    let file_name = format!("{}.txt", base_name);
    let output_file = output_dir.join(&file_name);

    tokio::fs::write(&output_file, &result.text)
        .await
        .map_err(|e| format!("Failed to write output: {}", e))?;

    let final_output = output_file.to_string_lossy().to_string();

    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "saving",
        "status": "completed",
        "message": format!("Saved to {}", file_name)
    }));

    Ok(FullPipelineResponse {
        success: true,
        segments: vec![],
        transcriptions: vec![],
        final_output,
        message: "Local transcription complete".to_string(),
        usage_summary: None,
    })
}

#[tauri::command]
pub async fn run_full_transcription_pipeline(
    window: Window,
    request: FullPipelineRequest,
) -> Result<FullPipelineResponse, String> {
    println!("Starting full transcription pipeline for: {}", request.file_path);

    // Provider dispatch
    if request.provider == ProviderId::LocalServer {
        return run_local_server_pipeline(&window, &request).await;
    }
    // Existing Gemini flow continues below

    // Emit step 1: File analysis
    let _ = window.emit(
        "processing-progress",
        ProcessingProgress {
            progress: 5.0,
            message: "Анализ файла...".to_string(),
        },
    );

    // Step 1: Split audio
    let _ = window.emit(
        "processing-progress",
        ProcessingProgress {
            progress: 10.0,
            message: "Разделение аудио на сегменты...".to_string(),
        },
    );

    let _processing_options = ProcessingOptions {
        max_duration_seconds: request.max_duration as u32,
        use_silence_detection: request.use_silence_detection,
        output_format: "mp3".to_string(),
    };

    let _ = window.emit("pipeline-stage", PipelineStageEvent {
        stage: "splitting".to_string(),
        status: "started".to_string(),
        message: "Разделение аудио на сегменты...".to_string(),
    });

    let audio_result = start_audio_processing(window.clone(), request.file_path.clone(), request.max_duration as u32, request.use_silence_detection).await?;

    let _ = window.emit("pipeline-stage", PipelineStageEvent {
        stage: "splitting".to_string(),
        status: "completed".to_string(),
        message: format!("Создано {} сегментов", audio_result.segments.len()),
    });

    // Step 2: Transcribe all segments
    let transcribe_request = TranscribeSegmentsRequest {
        segments: audio_result.segments.clone(),
        model: request.model,
        language: request.language,
        include_timestamps: request.include_timestamps,
        speaker_diarization: request.speaker_diarization,
        temperature: request.temperature,
        diarization_mode: request.diarization_mode,
    };

    let _ = window.emit("pipeline-stage", PipelineStageEvent {
        stage: "transcription".to_string(),
        status: "started".to_string(),
        message: format!("Транскрибирование {} сегментов...", audio_result.segments.len()),
    });

    let _ = window.emit(
        "processing-progress",
        ProcessingProgress {
            progress: 50.0,
            message: "Транскрибирование сегментов...".to_string(),
        },
    );

    let transcription_result = transcribe_segments(window.clone(), transcribe_request).await?;

    let transcription_status = if transcription_result.success { "completed" } else { "error" };
    let transcription_message = if transcription_result.success {
        format!("Транскрибировано {} сегментов", transcription_result.transcriptions.len())
    } else {
        format!(
            "Транскрибировано {} из {} сегментов ({} с ошибкой)",
            transcription_result.transcriptions.len(),
            transcription_result.total_segments,
            transcription_result.failed_segments.len(),
        )
    };
    let _ = window.emit("pipeline-stage", PipelineStageEvent {
        stage: "transcription".to_string(),
        status: transcription_status.to_string(),
        message: transcription_message,
    });

    // Step 3: Merge and export
    let _ = window.emit("pipeline-stage", PipelineStageEvent {
        stage: "merging".to_string(),
        status: "started".to_string(),
        message: "Объединение и экспорт...".to_string(),
    });

    let _ = window.emit(
        "processing-progress",
        ProcessingProgress {
            progress: 90.0,
            message: "Объединение и экспорт...".to_string(),
        },
    );

    let file_paths: Vec<String> = transcription_result
        .transcriptions
        .iter()
        .map(|t| t.path.clone())
        .collect();

    // Merge transcriptions
    let _merge_result = merge_transcriptions(file_paths, request.output_format.clone()).await?;

    // Export to final location
    let export_result = export_merged_transcription(
        request.output_path,
        request.file_name,
        request.output_format,
        request.timecode_format,
        None, // custom_timecode_format
        request.include_extended_info,
    ).await?;

    let final_output = export_result
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();

    let _ = window.emit("pipeline-stage", PipelineStageEvent {
        stage: "merging".to_string(),
        status: "completed".to_string(),
        message: format!("Сохранено: {}", final_output),
    });

    let pipeline_success = transcription_result.success;
    let pipeline_message = if pipeline_success {
        "Full pipeline completed successfully".to_string()
    } else {
        format!(
            "Pipeline completed with {} failed segments",
            transcription_result.failed_segments.len(),
        )
    };

    Ok(FullPipelineResponse {
        success: pipeline_success,
        segments: audio_result.segments,
        transcriptions: transcription_result.transcriptions,
        final_output,
        message: pipeline_message,
        usage_summary: transcription_result.usage_summary,
    })
}

#[tauri::command]
pub async fn test_provider_connection(
    provider: ProviderId,
    server_url: Option<String>,
) -> Result<ProviderHealth, String> {
    match provider {
        ProviderId::GeminiCloud => {
            let storage = SecureStorage::new();
            let has_key = storage.has_provider_key(ProviderId::GeminiCloud).await;
            Ok(ProviderHealth {
                ok: has_key,
                provider: ProviderId::GeminiCloud,
                endpoint: None,
                server_version: None,
                account_label: None,
                message: if has_key {
                    "API key configured".to_string()
                } else {
                    "No API key stored".to_string()
                },
            })
        }
        ProviderId::LocalServer => {
            let url = server_url.ok_or("Server URL is required")?;
            if url.trim().is_empty() {
                return Err("Server URL is empty".to_string());
            }

            let storage = SecureStorage::new();
            let api_key = storage
                .retrieve_provider_key(ProviderId::LocalServer)
                .await
                .map_err(|_| "No Local Server API key saved".to_string())?;

            let client = LocalServerClient::new(&url, &api_key);

            // Step 1: health check
            let health = client.health_check().await.map_err(|e| e.to_string())?;

            // Step 2: auth check
            let auth = client.auth_check().await.map_err(|e| e.to_string())?;

            let message = format!("Connected: stenograf-locald v{}", health.version);
            Ok(ProviderHealth {
                ok: true,
                provider: ProviderId::LocalServer,
                endpoint: Some(url),
                server_version: Some(health.version),
                account_label: Some(format!("{} ({})", auth.key_name, auth.key_prefix)),
                message,
            })
        }
    }
}

#[cfg(test)]
mod event_tests {
    use super::*;

    #[test]
    fn pipeline_stage_event_serializes() {
        let event = PipelineStageEvent {
            stage: "splitting".to_string(),
            status: "started".to_string(),
            message: "Test".to_string(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("splitting"));
        assert!(json.contains("started"));
    }

    #[test]
    fn transcription_segment_event_serializes() {
        let event = TranscriptionSegmentEvent {
            index: 0,
            total: 3,
            status: "completed".to_string(),
            text_length: 1500,
            segment_name: "seg_001.mp3".to_string(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"index\":0"));
        assert!(json.contains("\"total\":3"));
        assert!(json.contains("seg_001.mp3"));
    }
}
