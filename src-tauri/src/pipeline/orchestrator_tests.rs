use super::*;
use crate::gemini::transcription::DiarizationMode;
use tempfile::TempDir;

#[test]
fn test_pipeline_config_default() {
    let config = PipelineConfig::default();

    assert_eq!(config.model, "gemini-2.5-flash");
    assert_eq!(config.output_format, "txt");
    assert_eq!(config.max_chunk_duration, 1800); // 30 minutes
    assert!(config.stages.split);
    assert!(config.stages.transcribe);
    assert!(config.stages.merge);
    assert!(config.use_silence_detection);
    assert!(config.include_timestamps);
    assert!(!config.speaker_diarization);
    assert_eq!(config.diarization_mode, Some("universal".to_string()));
    assert_eq!(config.temperature, 0.0);
    assert_eq!(config.context_window, 500);
    assert!(config.use_cache);
}

#[test]
fn test_model_resolution_via_from_id() {
    assert!(matches!(
        GeminiModel::from_id("gemini-2.5-flash"),
        GeminiModel::Flash25
    ));
    assert!(matches!(
        GeminiModel::from_id("gemini-2.5-flash-lite"),
        GeminiModel::Flash25Lite
    ));
    assert!(matches!(
        GeminiModel::from_id("gemini-2.5-pro"),
        GeminiModel::Pro25
    ));

    // Test backward compatibility
    assert!(matches!(
        GeminiModel::from_id("gemini-2.0-flash"),
        GeminiModel::Flash25
    ));
    assert!(matches!(
        GeminiModel::from_id("gemini-2.0-flash-8b"),
        GeminiModel::Flash25Lite
    ));
    assert!(matches!(
        GeminiModel::from_id("gemini-1.5-flash"),
        GeminiModel::Flash25
    ));

    // Test custom model
    assert!(matches!(
        GeminiModel::from_id("my-custom-model"),
        GeminiModel::Custom(_)
    ));
}

#[test]
fn test_resolve_language() {
    assert!(matches!(
        TranscriptionPipeline::resolve_language(Some("ru")),
        Language::Russian
    ));
    assert!(matches!(
        TranscriptionPipeline::resolve_language(Some("en")),
        Language::English
    ));
    assert!(matches!(
        TranscriptionPipeline::resolve_language(Some("auto")),
        Language::Auto
    ));
    assert!(matches!(
        TranscriptionPipeline::resolve_language(None),
        Language::Russian
    ));
}

#[test]
fn test_format_timestamp() {
    assert_eq!(TranscriptionPipeline::format_timestamp(0.0), "00:00:00.000");
    assert_eq!(TranscriptionPipeline::format_timestamp(61.5), "00:01:01.500");
    assert_eq!(TranscriptionPipeline::format_timestamp(3661.123), "01:01:01.123");
}

#[test]
fn test_pipeline_default_config() {
    let config = PipelineConfig::default();
    // Verify the default model matches the current recommended model
    assert!(matches!(GeminiModel::from_id(&config.model), GeminiModel::Flash25));
}

#[test]
fn test_build_transcription_options() {
    let pipeline = TranscriptionPipeline::new();
    let config = PipelineConfig {
        language: Some("ru".to_string()),
        include_timestamps: true,
        speaker_diarization: false,
        diarization_mode: Some("court".to_string()),
        temperature: 0.5,
        context_window: 1000,
        ..PipelineConfig::default()
    };

    let options = pipeline.build_transcription_options(&config);

    assert!(matches!(options.language, Language::Russian));
    assert!(options.include_timestamps);
    assert!(!options.speaker_diarization);
    assert_eq!(options.temperature, 0.5);
    assert_eq!(options.context_window, 1000);
    assert!(matches!(options.punctuation_mode, PunctuationMode::Auto));
    assert!(matches!(options.output_format, OutputFormat::PlainText));
    assert!(matches!(options.diarization_mode, DiarizationMode::Court));
}

#[test]
fn test_config_hash_ignores_diarization_mode_when_off() {
    let pipeline = TranscriptionPipeline::new();
    let config1 = PipelineConfig {
        speaker_diarization: false,
        diarization_mode: Some("universal".to_string()),
        ..PipelineConfig::default()
    };
    let config2 = PipelineConfig {
        speaker_diarization: false,
        diarization_mode: Some("court".to_string()),
        ..PipelineConfig::default()
    };
    assert_eq!(
        pipeline.calculate_config_hash(&config1),
        pipeline.calculate_config_hash(&config2),
    );
}

#[test]
fn test_config_hash_differs_by_diarization_mode_when_on() {
    let pipeline = TranscriptionPipeline::new();
    let config1 = PipelineConfig {
        speaker_diarization: true,
        diarization_mode: Some("universal".to_string()),
        ..PipelineConfig::default()
    };
    let config2 = PipelineConfig {
        speaker_diarization: true,
        diarization_mode: Some("court".to_string()),
        ..PipelineConfig::default()
    };
    assert_ne!(
        pipeline.calculate_config_hash(&config1),
        pipeline.calculate_config_hash(&config2),
    );
}

#[tokio::test]
async fn test_storage_manager_integration() {
    let pipeline = TranscriptionPipeline::new();
    let temp_dir = TempDir::new().expect("Failed to create temp directory");
    let test_file = temp_dir.path().join("test_audio.mp3");

    // Create a dummy file
    std::fs::write(&test_file, b"dummy audio data").expect("Failed to write test file");

    // Test work directory creation
    let work_dir = pipeline.storage_manager
        .create_work_directory(&test_file)
        .await;

    assert!(work_dir.is_ok());
    let work_dir = work_dir.unwrap();
    assert!(work_dir.exists());
}
