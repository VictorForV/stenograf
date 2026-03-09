export interface PipelineSettings {
  // Stage control
  stages: {
    split: boolean;
    transcribe: boolean;
    merge: boolean;
  };

  // Audio processing
  maxChunkDuration: number; // in minutes
  useSilenceDetection: boolean;

  // Transcription
  model: string;
  language: string;
  includeTimestamps: boolean;
  speakerDiarization: boolean;
  diarizationMode: 'universal' | 'court';
  temperature: number;
  contextWindow: number;

  // Output
  outputFormat: string;
  timecodeFormat: string;
  includeExtendedInfo: boolean;

  // Advanced
  useCache: boolean;
  autoCleanup: boolean;
  saveIntermediate: boolean;

  // Provider selection
  provider: 'gemini_cloud' | 'local_server';

  // Local Server settings (used only when provider=local_server)
  localServerUrl: string;
  localSpeakerDiarization: boolean;
}

export const DEFAULT_SETTINGS: PipelineSettings = {
  stages: {
    split: true,
    transcribe: true,
    merge: true,
  },

  maxChunkDuration: 30,
  useSilenceDetection: true,

  model: 'gemini-2.5-flash',
  language: 'ru',
  includeTimestamps: true,
  speakerDiarization: false,
  diarizationMode: 'universal',
  temperature: 0.0,
  contextWindow: 500,

  outputFormat: 'txt',
  timecodeFormat: 'hms',
  includeExtendedInfo: false,

  useCache: true,
  autoCleanup: false,
  saveIntermediate: true,

  provider: 'gemini_cloud',
  localServerUrl: '',
  localSpeakerDiarization: false,
};

export class PersistService {
  private readonly STORAGE_KEY = 'transcription_pipeline_settings';
  private updateCallbacks: Set<(settings: PipelineSettings) => void> = new Set();
  private debounceTimers: Map<string, number> = new Map();

  async initialize(): Promise<void> {
    const stored = this.getStoredSettings();
    if (!stored) {
      this.saveSettings(DEFAULT_SETTINGS);
    }
  }

  private getStoredSettings(): PipelineSettings | null {
    try {
      const stored = localStorage.getItem(this.STORAGE_KEY);
      if (!stored) return null;
      return JSON.parse(stored) as PipelineSettings;
    } catch (error) {
      console.error('Failed to parse stored settings:', error);
      return null;
    }
  }

  private saveSettings(settings: PipelineSettings): void {
    try {
      localStorage.setItem(this.STORAGE_KEY, JSON.stringify(settings));
    } catch (error) {
      console.error('Failed to save settings:', error);
    }
  }

  async getSettings(): Promise<PipelineSettings> {
    const stored = this.getStoredSettings();
    if (!stored) return { ...DEFAULT_SETTINGS };

    // Merge stored values on top of defaults — guarantees all fields exist
    const merged: PipelineSettings = { ...DEFAULT_SETTINGS, ...stored };

    // Migrate deprecated model IDs
    const MODEL_MIGRATIONS: Record<string, string> = {
      'gemini-2.0-flash': 'gemini-2.5-flash',
      'gemini-2.0-flash-8b': 'gemini-2.5-flash-lite',
      'gemini-2.0-flash-lite': 'gemini-2.5-flash-lite',
      'gemini-1.5-flash': 'gemini-2.5-flash',
    };
    if (merged.model && MODEL_MIGRATIONS[merged.model]) {
      merged.model = MODEL_MIGRATIONS[merged.model];
    }

    // Persist the merged result so future loads don't re-merge
    this.saveSettings(merged);
    return merged;
  }

  async getSetting<K extends keyof PipelineSettings>(
    key: K
  ): Promise<PipelineSettings[K]> {
    const settings = await this.getSettings();
    return settings[key];
  }

  async updateSetting<K extends keyof PipelineSettings>(
    key: K,
    value: PipelineSettings[K],
    debounceMs: number = 0
  ): Promise<void> {
    if (debounceMs > 0) {
      const existingTimer = this.debounceTimers.get(key as string);
      if (existingTimer) {
        clearTimeout(existingTimer);
      }

      return new Promise((resolve) => {
        const timer = window.setTimeout(async () => {
          await this.performUpdate(key, value);
          this.debounceTimers.delete(key as string);
          resolve();
        }, debounceMs);
        this.debounceTimers.set(key as string, timer);
      });
    }

    await this.performUpdate(key, value);
  }

  private async performUpdate<K extends keyof PipelineSettings>(
    key: K,
    value: PipelineSettings[K]
  ): Promise<void> {
    const settings = await this.getSettings();
    settings[key] = value;
    this.saveSettings(settings);
    this.notifyCallbacks(settings);
  }

  async updateSettings(
    partial: Partial<PipelineSettings>,
    debounceMs: number = 0
  ): Promise<void> {
    if (debounceMs > 0) {
      const debounceKey = 'batch_update';
      const existingTimer = this.debounceTimers.get(debounceKey);
      if (existingTimer) {
        clearTimeout(existingTimer);
      }

      return new Promise((resolve) => {
        const timer = window.setTimeout(async () => {
          await this.performBatchUpdate(partial);
          this.debounceTimers.delete(debounceKey);
          resolve();
        }, debounceMs);
        this.debounceTimers.set(debounceKey, timer);
      });
    }

    await this.performBatchUpdate(partial);
  }

  private async performBatchUpdate(
    partial: Partial<PipelineSettings>
  ): Promise<void> {
    const settings = await this.getSettings();
    const updated = { ...settings, ...partial };
    this.saveSettings(updated);
    this.notifyCallbacks(updated);
  }

  async resetToDefaults(): Promise<void> {
    this.saveSettings(DEFAULT_SETTINGS);
    this.notifyCallbacks(DEFAULT_SETTINGS);
  }

  onSettingsChange(callback: (settings: PipelineSettings) => void): () => void {
    this.updateCallbacks.add(callback);
    return () => {
      this.updateCallbacks.delete(callback);
    };
  }

  private notifyCallbacks(settings: PipelineSettings): void {
    this.updateCallbacks.forEach((callback) => {
      try {
        callback(settings);
      } catch (error) {
        console.error('Error in settings callback:', error);
      }
    });
  }

  async export(): Promise<string> {
    const settings = await this.getSettings();
    return JSON.stringify(settings, null, 2);
  }

  async import(json: string): Promise<void> {
    try {
      const settings = JSON.parse(json) as PipelineSettings;
      const validated = this.validateSettings(settings);
      this.saveSettings(validated);
      this.notifyCallbacks(validated);
    } catch (error) {
      throw new Error(`Failed to import settings: ${error}`);
    }
  }

  private validateSettings(settings: any): PipelineSettings {
    const validated = { ...DEFAULT_SETTINGS };

    if (settings.stages) {
      validated.stages = {
        split: Boolean(settings.stages.split ?? DEFAULT_SETTINGS.stages.split),
        transcribe: Boolean(settings.stages.transcribe ?? DEFAULT_SETTINGS.stages.transcribe),
        merge: Boolean(settings.stages.merge ?? DEFAULT_SETTINGS.stages.merge),
      };
    }

    if (typeof settings.maxChunkDuration === 'number') {
      validated.maxChunkDuration = Math.max(1, Math.min(120, settings.maxChunkDuration));
    }

    if (typeof settings.useSilenceDetection === 'boolean') {
      validated.useSilenceDetection = settings.useSilenceDetection;
    }

    if (typeof settings.model === 'string') {
      validated.model = settings.model;
    }

    if (typeof settings.language === 'string') {
      validated.language = settings.language;
    }

    if (typeof settings.includeTimestamps === 'boolean') {
      validated.includeTimestamps = settings.includeTimestamps;
    }

    if (typeof settings.speakerDiarization === 'boolean') {
      validated.speakerDiarization = settings.speakerDiarization;
    }

    const validModes = ['universal', 'court'];
    if (typeof settings.diarizationMode === 'string' && validModes.includes(settings.diarizationMode)) {
      validated.diarizationMode = settings.diarizationMode as 'universal' | 'court';
    }

    if (typeof settings.temperature === 'number') {
      validated.temperature = Math.max(0, Math.min(2, settings.temperature));
    }

    if (typeof settings.contextWindow === 'number') {
      validated.contextWindow = Math.max(0, Math.min(2000, settings.contextWindow));
    }

    if (typeof settings.outputFormat === 'string') {
      validated.outputFormat = settings.outputFormat;
    }

    if (typeof settings.timecodeFormat === 'string') {
      validated.timecodeFormat = settings.timecodeFormat;
    }

    if (typeof settings.includeExtendedInfo === 'boolean') {
      validated.includeExtendedInfo = settings.includeExtendedInfo;
    }

    if (typeof settings.useCache === 'boolean') {
      validated.useCache = settings.useCache;
    }

    if (typeof settings.autoCleanup === 'boolean') {
      validated.autoCleanup = settings.autoCleanup;
    }

    if (typeof settings.saveIntermediate === 'boolean') {
      validated.saveIntermediate = settings.saveIntermediate;
    }

    const validProviders = ['gemini_cloud', 'local_server'];
    if (typeof settings.provider === 'string' && validProviders.includes(settings.provider)) {
      validated.provider = settings.provider as 'gemini_cloud' | 'local_server';
    }

    if (typeof settings.localServerUrl === 'string') {
      validated.localServerUrl = settings.localServerUrl;
    }

    if (typeof settings.localSpeakerDiarization === 'boolean') {
      validated.localSpeakerDiarization = settings.localSpeakerDiarization;
    }

    return validated;
  }
}