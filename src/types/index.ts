// Type definitions for Stenograf

// Provider types
export type ProviderId = 'gemini_cloud' | 'local_server';

export interface ProviderHealth {
  ok: boolean;
  provider: ProviderId;
  endpoint?: string;
  server_version?: string;
  account_label?: string;
  message: string;
}

export interface TauriApi {
  invoke: <T = any>(cmd: string, args?: any) => Promise<T>;
}

export interface TauriDialog {
  open: (options?: OpenDialogOptions) => Promise<string | string[] | null>;
}

export interface TauriListen {
  <T = any>(event: string, handler: (event: Event<T>) => void): Promise<() => void>;
}

export interface OpenDialogOptions {
  multiple?: boolean;
  directory?: boolean;
  defaultPath?: string;
  filters?: FileFilter[];
}

export interface FileFilter {
  name: string;
  extensions: string[];
}

export interface Event<T = any> {
  payload: T;
}

// Backend data structures
export interface FileInfo {
  name: string;
  duration: string;
  size: string;
  path: string;
}

export interface ProcessingProgress {
  progress: number;
  message: string;
}

export interface ProcessingResult {
  success: boolean;
  output_files: string[];
  message: string;
  segments: SegmentInfo[];
}

export interface TranscriptionResult {
  path: string;
  text: string;
  segment_index: number;
  start_time: number;
  confidence: number;
  tokens_used: number;
}

export interface UsageSummary {
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
  estimatedCostUsd: number;
}

export interface FailedSegment {
  index: number;
  error: string;
}

export interface TranscribeSegmentsResponse {
  success: boolean;
  transcriptions: TranscriptionResult[];
  message: string;
  failed_segments: FailedSegment[];
  total_segments: number;
  usage_summary?: UsageSummary;
}

export interface FullPipelineResponse {
  success: boolean;
  segments: SegmentInfo[];
  transcriptions: TranscriptionResult[];
  final_output: string;
  message: string;
  usage_summary?: UsageSummary;
}

export interface SegmentInfo {
  path: string;
  duration: string;
  start_time: number;
  chunk_number: number;
}

export interface PipelineRequest {
  file_path: string;
  config: PipelineConfig;
}

export interface PipelineConfig {
  stages: PipelineStages;
  auto_cleanup: boolean;
  save_intermediate: boolean;
  max_chunk_duration: number;
  output_format: string;
  model: string;
  api_key?: string;
  use_silence_detection: boolean;
  language?: string;
  include_timestamps: boolean;
  speaker_diarization: boolean;
  diarization_mode: 'universal' | 'court';
  temperature: number;
  context_window: number;
  use_cache: boolean;
}

export interface PipelineStages {
  split: boolean;
  transcribe: boolean;
  merge: boolean;
}

export interface ApiKeyStatus {
  stored: boolean;
  valid: boolean;
}

export interface PipelineStatus {
  state: PipelineState;
  overall_progress: number;
}

export interface PipelineState {
  stage: string;
  progress: number;
  message: string;
}

export interface PipelineEvent {
  type: 'stage_started' | 'progress' | 'chunk_completed' | 'stage_completed' | 'completed' | 'error';
  stage?: string;
  current?: number;
  total?: number;
  percent?: number;
  message?: string;
  outputPath?: string;
}

export interface ModelInfo {
  id: string;
  name: string;
  description: string;
  free_tier: boolean;
  limits: ModelLimits;
}

export interface ModelLimits {
  requests_per_minute: number;
  tokens_per_minute: number;
  requests_per_day: number;
}

// Frontend component interfaces
export interface ComponentOptions {
  containerId: string;
  onUpdate?: (data: any) => void;
}

export interface ApiKeyManagerOptions extends ComponentOptions {
  onKeyStatusChange?: (status: ApiKeyStatus) => void;
}

export interface ModelSelectorOptions extends ComponentOptions {
  models?: ModelInfo[];
  selectedModel?: string;
  onModelChange?: (model: string) => void;
}

export interface PipelineControlOptions extends ComponentOptions {
  onPipelineStart?: () => void;
  onPipelineComplete?: (result: any) => void;
  onPipelineError?: (error: string) => void;
}

export type ProcessingCallback = (progress: number, message: string) => void;
export type PipelineEventCallback = (event: PipelineEvent) => void;

// Error types
export interface TranscriptionError {
  stage: string;
  message: string;
  details?: any;
}

export interface ValidationError {
  field: string;
  message: string;
}

// UI State types
export interface UIState {
  selectedFile: string | null;
  transcriptionFiles: string[];
  isProcessing: boolean;
  currentStage: string | null;
  progress: number;
  lastOutputPath: string | null;
}

export interface DropZoneState {
  isDragOver: boolean;
  isLoading: boolean;
  hasError: boolean;
  isSuccess: boolean;
}
