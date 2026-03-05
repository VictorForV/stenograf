use super::checkpoint::{CheckpointManager, PipelineCheckpoint};
use super::stages::{PipelineEvent, TranscriptionFile};
use crate::audio::{AudioProcessor, ProcessingOptions};
use crate::gemini::models::{Language, OutputFormat, PunctuationMode};
use crate::gemini::transcription::AudioChunk as GeminiAudioChunk;
use crate::gemini::models::UsageSummary;
use crate::gemini::{
    ChunkTranscription, GeminiClient, GeminiModel, TranscriptionEngine, TranscriptionOptions,
};
use crate::merger::{FileFormat, MergeOptions, TranscriptionMerger};
use crate::storage::{ResultCache, StorageManager, WorkspaceInfo};
use anyhow::{anyhow, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::fs;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineConfig {
    pub stages: PipelineStages,
    pub auto_cleanup: bool,
    pub save_intermediate: bool,
    pub max_chunk_duration: u64,
    pub output_format: String,
    pub model: String,
    pub api_key: Option<String>,
    pub use_silence_detection: bool,
    pub language: Option<String>,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub temperature: f32,
    pub context_window: usize,
    pub use_cache: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineStages {
    pub split: bool,
    pub transcribe: bool,
    pub merge: bool,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            stages: PipelineStages {
                split: true,
                transcribe: true,
                merge: true,
            },
            auto_cleanup: false,
            save_intermediate: true,
            max_chunk_duration: 1800,
            output_format: "txt".to_string(),
            model: "gemini-2.5-flash".to_string(),
            api_key: None,
            use_silence_detection: true,
            language: None,
            include_timestamps: true,
            speaker_diarization: false,
            temperature: 0.0,
            context_window: 500,
            use_cache: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredChunkMeta {
    path: PathBuf,
    start_time: f64,
    end_time: f64,
    duration: f64,
    index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredTranscriptionMeta {
    path: PathBuf,
    start_time: f64,
    end_time: f64,
    chunk_index: usize,
}

pub struct TranscriptionPipeline {
    storage_manager: StorageManager,
}

impl TranscriptionPipeline {
    pub fn new() -> Self {
        Self {
            storage_manager: StorageManager::new(),
        }
    }

    pub async fn execute(
        &self,
        input_file: &Path,
        config: PipelineConfig,
        event_tx: mpsc::Sender<PipelineEvent>,
    ) -> Result<PathBuf> {
        let work_dir = self
            .storage_manager
            .create_work_directory(input_file)
            .await?;

        // Initialize checkpoint system
        let checkpoint_manager = CheckpointManager::new(&work_dir);
        let config_hash = self.calculate_config_hash(&config);

        // Check for existing checkpoint
        let _checkpoint = match checkpoint_manager.load_checkpoint().await? {
            Some(existing) if existing.can_resume_from(&config_hash) => {
                log::info!("Found resumable checkpoint: {}", existing.get_resume_description());
                self.emit(
                    &event_tx,
                    PipelineEvent::Info {
                        message: format!("Resuming from previous run: {}", existing.get_resume_description()),
                    },
                ).await?;
                existing
            }
            Some(_existing) => {
                log::warn!("Found incompatible checkpoint, starting fresh");
                self.emit(
                    &event_tx,
                    PipelineEvent::Warning {
                        message: "Previous run configuration differs, starting fresh".to_string(),
                    },
                ).await?;
                checkpoint_manager.clear_checkpoint().await?;
                PipelineCheckpoint::new(input_file.to_path_buf(), work_dir.clone(), config_hash.clone())
            }
            None => {
                PipelineCheckpoint::new(input_file.to_path_buf(), work_dir.clone(), config_hash.clone())
            }
        };

        let chunks = if config.stages.split {
            self.emit(
                &event_tx,
                PipelineEvent::StageStarted {
                    stage: "splitting".to_string(),
                    total: 0,
                },
            )
            .await?;

            let chunks = self
                .split_audio(input_file, &work_dir, &config, &event_tx)
                .await?;

            self.emit(
                &event_tx,
                PipelineEvent::StageCompleted {
                    stage: "splitting".to_string(),
                },
            )
            .await?;

            self.update_workspace(&work_dir, |workspace| {
                workspace.audio_chunks = chunks.iter().map(|c| c.path.clone()).collect();
            })
            .await?;

            chunks
        } else {
            self.load_existing_chunks(&work_dir).await?
        };

        if chunks.is_empty() {
            return Err(anyhow!("No audio chunks available for transcription"));
        }

        let transcriptions = if config.stages.transcribe {
            self.emit(
                &event_tx,
                PipelineEvent::StageStarted {
                    stage: "transcription".to_string(),
                    total: chunks.len(),
                },
            )
            .await?;

            let (results, _usage_summary) = self
                .transcribe_chunks(chunks.clone(), &work_dir, &config, &event_tx)
                .await?;

            self.emit(
                &event_tx,
                PipelineEvent::StageCompleted {
                    stage: "transcription".to_string(),
                },
            )
            .await?;

            self.update_workspace(&work_dir, |workspace| {
                workspace.transcription_files = results.iter().map(|t| t.path.clone()).collect();
            })
            .await?;

            results
        } else {
            self.load_existing_transcriptions(&work_dir).await?
        };

        if transcriptions.is_empty() {
            return Err(anyhow!("No transcriptions were produced"));
        }

        let output = if config.stages.merge {
            self.emit(
                &event_tx,
                PipelineEvent::StageStarted {
                    stage: "merging".to_string(),
                    total: transcriptions.len(),
                },
            )
            .await?;

            let merged = self
                .merge_transcriptions(&transcriptions, &work_dir, &config.output_format)
                .await?;

            self.emit(
                &event_tx,
                PipelineEvent::StageCompleted {
                    stage: "merging".to_string(),
                },
            )
            .await?;

            self.update_workspace(&work_dir, |workspace| {
                workspace.final_output = Some(merged.clone());
            })
            .await?;

            merged
        } else {
            work_dir.join(format!("final_transcription.{}", &config.output_format))
        };

        // Always preserve intermediate files in user-visible location
        // Cleanup is disabled to keep segments and transcriptions
        // if config.auto_cleanup || !config.save_intermediate {
        //     self.cleanup_intermediate_files(&work_dir, config.save_intermediate)
        //         .await?;
        // }

        self.emit(
            &event_tx,
            PipelineEvent::PipelineCompleted {
                output_path: output.to_string_lossy().to_string(),
            },
        )
        .await?;

        Ok(output)
    }

    async fn split_audio(
        &self,
        input_file: &Path,
        work_dir: &Path,
        config: &PipelineConfig,
        event_tx: &mpsc::Sender<PipelineEvent>,
    ) -> Result<Vec<GeminiAudioChunk>> {
        let processor = AudioProcessor::new()?;
        processor.initialize().await?;

        let options = ProcessingOptions {
            max_duration_seconds: config.max_chunk_duration as u32,
            use_silence_detection: config.use_silence_detection,
            output_format: "mp3".to_string(), // Изменено на MP3 для экономии места
        };

        let progress_tx = event_tx.clone();
        let progress_stage = "splitting".to_string();
        let progress_callback = move |progress: f32, _message: String| {
            let _ = progress_tx.try_send(PipelineEvent::Progress {
                stage: progress_stage.clone(),
                current: progress.round() as usize,
                total: 100,
                percent: progress,
            });
        };

        let chunks_dir = self.storage_manager.get_chunks_directory(work_dir).await;
        fs::create_dir_all(&chunks_dir).await?;

        let input_path = input_file.to_string_lossy().to_string();

        // Pass the target chunks directory to processor for direct output
        let raw_chunks = processor
            .process_audio_file_to_directory(&input_path, &chunks_dir, options, progress_callback)
            .await?;

        let mut stored_chunks = Vec::new();
        let mut pipeline_chunks = Vec::new();

        for (idx, chunk) in raw_chunks.into_iter().enumerate() {
            // Files are already in the correct location, no need to move them
            log::info!("Using chunk directly from {:?}", chunk.path);

            let start_time = chunk.start_time;
            let end_time = chunk.start_time + chunk.duration;

            stored_chunks.push(StoredChunkMeta {
                path: chunk.path.clone(),
                start_time,
                end_time,
                duration: chunk.duration,
                index: idx,
            });

            pipeline_chunks.push(GeminiAudioChunk {
                path: chunk.path,
                start_time,
                end_time,
                duration: chunk.duration,
                index: idx,
            });
        }

        let metadata_path = chunks_dir.join("chunks.json");
        let metadata_json = serde_json::to_string_pretty(&stored_chunks)?;
        fs::write(metadata_path, metadata_json).await?;

        Ok(pipeline_chunks)
    }

    async fn transcribe_chunks(
        &self,
        chunks: Vec<GeminiAudioChunk>,
        work_dir: &Path,
        config: &PipelineConfig,
        event_tx: &mpsc::Sender<PipelineEvent>,
    ) -> Result<(Vec<TranscriptionFile>, Option<UsageSummary>)> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key is required for transcription"))?;

        let model = Self::resolve_model(&config.model);
        let client = GeminiClient::new(api_key, model.clone()).await?;
        let options = self.build_transcription_options(config);
        let engine = TranscriptionEngine::new(client, options);

        #[cfg(debug_assertions)]
        let engine = {
            let debug_path = work_dir.parent().unwrap_or(work_dir).join(
                format!(
                    "{}_pipeline",
                    work_dir.file_name().unwrap_or_default().to_string_lossy()
                        .trim_end_matches("_segments").trim_end_matches("_transcription")
                ),
            );
            let debug_dir = match crate::gemini::debug_dump::create_debug_dir(&debug_path) {
                Ok(p) => Some(p),
                Err(e) => {
                    log::warn!("Failed to create debug dir: {}", e);
                    None
                }
            };
            engine.with_debug_dir(debug_dir)
        };

        let mut engine = engine;

        let cache_dir = work_dir.join("cache");
        let mut cache = ResultCache::new(cache_dir);
        cache.ensure_cache_directory().await?;

        let transcriptions_dir = self
            .storage_manager
            .get_transcriptions_directory(work_dir)
            .await;
        fs::create_dir_all(&transcriptions_dir).await?;

        let mut stored_meta = Vec::new();
        let mut results = Vec::new();
        let mut total_prompt_tokens: u32 = 0;
        let mut total_completion_tokens: u32 = 0;
        let total_chunks = chunks.len();

        for (index, chunk) in chunks.iter().enumerate() {
            if config.use_cache {
                if let Some(cached) = cache
                    .get_cached_transcription(&chunk.path, model.display_name())
                    .await?
                {
                    let transcript_path =
                        transcriptions_dir.join(format!("transcript_{:03}.txt", index + 1));
                    fs::write(&transcript_path, &cached.transcription).await?;

                    self.emit(
                        event_tx,
                        PipelineEvent::ChunkCompleted {
                            index,
                            path: transcript_path.to_string_lossy().to_string(),
                        },
                    )
                    .await?;

                    stored_meta.push(StoredTranscriptionMeta {
                        path: transcript_path.clone(),
                        start_time: chunk.start_time,
                        end_time: chunk.end_time,
                        chunk_index: index,
                    });

                    results.push(TranscriptionFile {
                        path: transcript_path,
                        content: cached.transcription,
                        start_time: chunk.start_time,
                        end_time: chunk.end_time,
                    });

                    continue;
                }
            }

            let stage_total = chunks.len();
            let progress_tx = event_tx.clone();
            let progress_stage = "transcription".to_string();

            let progress_callback = move |progress: f32| {
                let overall = ((index as f32) + (progress / 100.0)) / stage_total as f32 * 100.0;
                let _ = progress_tx.try_send(PipelineEvent::Progress {
                    stage: progress_stage.clone(),
                    current: index + 1,
                    total: stage_total,
                    percent: overall,
                });
            };

            let transcription = engine.process_chunk(chunk, progress_callback).await?;

            // Accumulate token usage
            let estimated_completion = (transcription.text.len() as u32) / 4;
            let estimated_prompt = transcription.tokens_used.saturating_sub(estimated_completion);
            total_prompt_tokens += estimated_prompt;
            total_completion_tokens += estimated_completion;

            // Emit usage update event
            let _ = self.emit(
                event_tx,
                PipelineEvent::UsageUpdate {
                    total_tokens: total_prompt_tokens + total_completion_tokens,
                    estimated_cost_usd: {
                        let pricing = model.pricing();
                        let input_rate = pricing.input_audio_per_m.unwrap_or(pricing.input_text_per_m);
                        (total_prompt_tokens as f64 / 1_000_000.0) * input_rate
                            + (total_completion_tokens as f64 / 1_000_000.0) * pricing.output_per_m
                    },
                    chunks_completed: results.len() + 1,
                    chunks_total: total_chunks,
                },
            ).await;

            let formatted =
                Self::format_chunk_transcription(&transcription, config.include_timestamps);
            let transcript_path =
                transcriptions_dir.join(format!("transcript_{:03}.txt", index + 1));
            fs::write(&transcript_path, &formatted).await?;

            if config.use_cache {
                cache
                    .cache_transcription(
                        &chunk.path,
                        &formatted,
                        &transcription.timestamps,
                        model.display_name(),
                        transcription.tokens_used,
                    )
                    .await?;
            }

            self.emit(
                event_tx,
                PipelineEvent::ChunkCompleted {
                    index,
                    path: transcript_path.to_string_lossy().to_string(),
                },
            )
            .await?;

            stored_meta.push(StoredTranscriptionMeta {
                path: transcript_path.clone(),
                start_time: chunk.start_time,
                end_time: chunk.end_time,
                chunk_index: index,
            });

            results.push(TranscriptionFile {
                path: transcript_path,
                content: formatted,
                start_time: chunk.start_time,
                end_time: chunk.end_time,
            });
        }

        let metadata_path = transcriptions_dir.join("transcriptions.json");
        let metadata_json = serde_json::to_string_pretty(&stored_meta)?;
        fs::write(metadata_path, metadata_json).await?;

        let usage_summary = if total_prompt_tokens + total_completion_tokens > 0 {
            let total = total_prompt_tokens + total_completion_tokens;
            let pricing = model.pricing();
            let input_rate = pricing.input_audio_per_m.unwrap_or(pricing.input_text_per_m);
            let cost = (total_prompt_tokens as f64 / 1_000_000.0) * input_rate
                + (total_completion_tokens as f64 / 1_000_000.0) * pricing.output_per_m;
            Some(UsageSummary {
                prompt_tokens: total_prompt_tokens,
                completion_tokens: total_completion_tokens,
                total_tokens: total,
                estimated_cost_usd: cost,
            })
        } else {
            None
        };

        Ok((results, usage_summary))
    }

    async fn merge_transcriptions(
        &self,
        transcriptions: &[TranscriptionFile],
        work_dir: &Path,
        output_format: &str,
    ) -> Result<PathBuf> {
        let output_dir = self.storage_manager.get_output_directory(work_dir).await;
        fs::create_dir_all(&output_dir).await?;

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
        let files: Vec<String> = transcriptions
            .iter()
            .map(|t| t.path.to_string_lossy().to_string())
            .collect();

        merger.add_files(files).await?;
        let merged_content = merger.merge().await?;

        let output_file = output_dir.join(format!("final_transcription.{}", output_format));
        fs::write(&output_file, merged_content).await?;

        Ok(output_file)
    }

    async fn load_existing_chunks(&self, work_dir: &Path) -> Result<Vec<GeminiAudioChunk>> {
        let chunks_dir = self.storage_manager.get_chunks_directory(work_dir).await;
        let metadata_path = chunks_dir.join("chunks.json");

        if metadata_path.exists() {
            let content = fs::read_to_string(&metadata_path).await?;
            let stored: Vec<StoredChunkMeta> = serde_json::from_str(&content)?;
            let mut chunks = Vec::with_capacity(stored.len());

            for item in stored {
                chunks.push(GeminiAudioChunk {
                    path: item.path,
                    start_time: item.start_time,
                    end_time: item.end_time,
                    duration: item.duration,
                    index: item.index,
                });
            }

            chunks.sort_by_key(|c| c.index);
            return Ok(chunks);
        }

        // Fallback: scan directory
        let mut chunks = Vec::new();
        if chunks_dir.exists() {
            let mut entries = fs::read_dir(&chunks_dir).await?;
            let mut files = Vec::new();

            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                if path.is_file() {
                    files.push(path);
                }
            }

            files.sort();
            for (idx, path) in files.into_iter().enumerate() {
                chunks.push(GeminiAudioChunk {
                    path,
                    start_time: idx as f64 * 30.0,
                    end_time: (idx + 1) as f64 * 30.0,
                    duration: 30.0,
                    index: idx,
                });
            }
        }

        Ok(chunks)
    }

    async fn load_existing_transcriptions(
        &self,
        work_dir: &Path,
    ) -> Result<Vec<TranscriptionFile>> {
        let transcriptions_dir = self
            .storage_manager
            .get_transcriptions_directory(work_dir)
            .await;
        let metadata_path = transcriptions_dir.join("transcriptions.json");

        if metadata_path.exists() {
            let content = fs::read_to_string(&metadata_path).await?;
            let stored: Vec<StoredTranscriptionMeta> = serde_json::from_str(&content)?;
            let mut results = Vec::with_capacity(stored.len());

            for item in stored {
                let text = fs::read_to_string(&item.path).await?;
                results.push(TranscriptionFile {
                    path: item.path,
                    content: text,
                    start_time: item.start_time,
                    end_time: item.end_time,
                });
            }

            results.sort_by(|a, b| a.start_time.partial_cmp(&b.start_time).unwrap());
            return Ok(results);
        }

        // Fallback: read all txt files
        let mut results = Vec::new();
        if transcriptions_dir.exists() {
            let mut entries = fs::read_dir(&transcriptions_dir).await?;
            let mut files = Vec::new();

            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("txt") {
                    files.push(path);
                }
            }

            files.sort();
            for (idx, path) in files.into_iter().enumerate() {
                let text = fs::read_to_string(&path).await?;
                results.push(TranscriptionFile {
                    path,
                    content: text,
                    start_time: idx as f64 * 30.0,
                    end_time: (idx + 1) as f64 * 30.0,
                });
            }
        }

        Ok(results)
    }

    async fn cleanup_intermediate_files(
        &self,
        work_dir: &Path,
        keep_transcriptions: bool,
    ) -> Result<()> {
        let chunks_dir = self.storage_manager.get_chunks_directory(work_dir).await;
        if chunks_dir.exists() {
            fs::remove_dir_all(&chunks_dir).await?;
        }

        if !keep_transcriptions {
            let transcriptions_dir = self
                .storage_manager
                .get_transcriptions_directory(work_dir)
                .await;
            if transcriptions_dir.exists() {
                fs::remove_dir_all(&transcriptions_dir).await?;
            }
        }

        Ok(())
    }

    async fn emit(&self, sender: &mpsc::Sender<PipelineEvent>, event: PipelineEvent) -> Result<()> {
        sender
            .send(event)
            .await
            .map_err(|e| anyhow!("Failed to send pipeline event: {}", e))
    }

    async fn update_workspace<F>(&self, work_dir: &Path, mut update: F) -> Result<()>
    where
        F: FnMut(&mut WorkspaceInfo),
    {
        let workspace_path = work_dir.to_string_lossy().to_string();
        let mut workspace = self
            .storage_manager
            .get_workspace_info(&workspace_path)
            .await?;

        update(&mut workspace);
        workspace.last_modified = Utc::now();
        workspace.total_size_bytes = self
            .storage_manager
            .calculate_workspace_size(work_dir)
            .await?;

        self.storage_manager
            .save_workspace_metadata(work_dir, &workspace)
            .await
    }

    fn resolve_model(model_id: &str) -> GeminiModel {
        GeminiModel::from_id(model_id)
    }

    fn resolve_language(language: Option<&str>) -> Language {
        match language {
            Some(lang)
                if lang.eq_ignore_ascii_case("ru") || lang.eq_ignore_ascii_case("russian") =>
            {
                Language::Russian
            }
            Some(lang)
                if lang.eq_ignore_ascii_case("en") || lang.eq_ignore_ascii_case("english") =>
            {
                Language::English
            }
            Some(lang) if lang.eq_ignore_ascii_case("auto") => Language::Auto,
            Some(lang) => Language::Custom(lang.to_string()),
            None => Language::Auto,
        }
    }

    fn build_transcription_options(&self, config: &PipelineConfig) -> TranscriptionOptions {
        TranscriptionOptions {
            language: Self::resolve_language(config.language.as_deref()),
            include_timestamps: config.include_timestamps,
            speaker_diarization: config.speaker_diarization,
            punctuation_mode: PunctuationMode::Auto,
            output_format: OutputFormat::PlainText,
            temperature: config.temperature,
            context_window: config.context_window,
        }
    }

    fn format_chunk_transcription(chunk: &ChunkTranscription, include_timestamps: bool) -> String {
        if include_timestamps && !chunk.timestamps.is_empty() {
            let mut lines = Vec::new();
            for ts in &chunk.timestamps {
                lines.push(format!(
                    "[{}] {}",
                    Self::format_timestamp(ts.start),
                    ts.text
                ));
            }
            return lines.join("\n");
        }

        chunk.text.trim().to_string()
    }

    fn format_timestamp(seconds: f64) -> String {
        let total_millis = (seconds * 1000.0).round() as i64;
        let hours = total_millis / 3_600_000;
        let minutes = (total_millis % 3_600_000) / 60_000;
        let secs = (total_millis % 60_000) / 1000;
        let millis = total_millis % 1000;
        format!("{:02}:{:02}:{:02}.{:03}", hours, minutes, secs, millis)
    }

    fn calculate_config_hash(&self, config: &PipelineConfig) -> String {
        let mut hasher = Sha256::new();

        // Hash critical configuration parameters that affect the pipeline
        hasher.update(config.model.as_bytes());
        hasher.update(config.max_chunk_duration.to_le_bytes());
        hasher.update([config.use_silence_detection as u8]);
        hasher.update([config.include_timestamps as u8]);
        hasher.update([config.speaker_diarization as u8]);
        hasher.update(config.temperature.to_le_bytes());
        hasher.update(config.context_window.to_le_bytes());

        if let Some(lang) = &config.language {
            hasher.update(lang.as_bytes());
        }

        format!("{:x}", hasher.finalize())[..16].to_string() // Use first 16 chars
    }
}

impl Default for TranscriptionPipeline {
    fn default() -> Self {
        Self::new()
    }
}

// #[cfg(test)]
// #[path = "orchestrator_tests.rs"]
// mod tests;
