#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod audio;
mod commands;
mod ffmpeg;
mod local_server;
mod merger;

// New modules for Gemini integration
mod gemini;
mod pipeline;
mod provider;
mod security;
mod storage;

use commands::*;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_file_info,
            start_audio_processing,
            start_transcription_pipeline,
            get_pipeline_status,
            save_api_key,
            remove_api_key,
            get_api_key_status,
            save_provider_api_key,
            remove_provider_api_key,
            get_provider_api_key_status,
            merge_transcriptions,
            export_merged_transcription,
            open_folder,
            transcribe_segments,
            preview_merged_transcription,
            run_full_transcription_pipeline,
            restore_pipeline_state,
            get_pipeline_settings,
            settings_to_pipeline_config,
            read_text_file,
            test_provider_connection
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
