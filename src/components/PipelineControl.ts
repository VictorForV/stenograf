import { ApiKeyManager } from './ApiKeyManager';
import { ModelSelector } from './ModelSelector';
import { PersistService } from '../services/PersistService';

type InvokeFn = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;
type ListenFn = (
  event: string,
  handler: (event: { payload: PipelineEvent }) => void,
) => Promise<() => void>;
type FileResolver = () => string | null;

type PipelineEvent =
  | { stage: string; total: number; type: 'stageStarted' }
  | { stage: string; total: number; current: number; percent: number; type: 'progress' }
  | { index: number; path: string; type: 'chunkCompleted' }
  | { stage: string; type: 'stageCompleted' }
  | { output_path: string; type: 'pipelineCompleted' }
  | { stage: string; error: string; type: 'error' };

type PipelineStatePayload =
  | { state: 'Idle' }
  | { state: 'Running'; data: { current_stage: string; progress: number } }
  | { state: 'Completed'; data: { output_path: string } }
  | { state: 'Failed'; data: { stage: string; error: string } };

interface PipelineStatusResponse {
  state: PipelineStatePayload;
  overall_progress: number;
}

interface PipelineConfigDto {
  stages: { split: boolean; transcribe: boolean; merge: boolean };
  autoCleanup: boolean;
  saveIntermediate: boolean;
  maxChunkDuration: number;
  outputFormat: string;
  model: string;
  apiKey?: string | null;
  useSilenceDetection: boolean;
  language?: string | null;
  includeTimestamps: boolean;
  speakerDiarization: boolean;
  temperature: number;
  contextWindow: number;
  useCache: boolean;
}

const STAGE_LABELS: Record<string, string> = {
  splitting: 'Разделение аудио',
  transcription: 'Транскрибирование',
  merging: 'Объединение результатов',
};

export class PipelineControl {
  private readonly invoke: InvokeFn;
  private readonly listen: ListenFn;
  private readonly resolveFile: FileResolver;
  private readonly modelSelector: ModelSelector | null;
  private readonly apiKeyManager: ApiKeyManager;
  private readonly persistService: PersistService;

  private readonly startButton: HTMLButtonElement;
  private readonly statusText: HTMLElement;
  private readonly progressFill: HTMLElement;
  private readonly progressSection: HTMLElement;
  private readonly stageStatus: HTMLElement;
  private readonly languageSelect: HTMLSelectElement;
  private readonly languageInput: HTMLInputElement;

  constructor(
    invoke: InvokeFn,
    listen: ListenFn,
    resolveFile: FileResolver,
    modelSelector: ModelSelector | null,
    apiKeyManager: ApiKeyManager,
    persistService: PersistService,
  ) {
    const startBtn = document.getElementById('pipelineStartBtn');
    const statusText = document.getElementById('pipelineStatusText');
    const progressFill = document.getElementById('pipelineProgressFill');
    const progressSection = document.getElementById('pipelineProgressSection');
    const stageStatus = document.getElementById('pipelineStageStatus');
    const languageSelect = document.getElementById('pipelineLanguageSelect');
    const languageInput = document.getElementById('pipelineLanguageInput');

    if (
      !startBtn ||
      !statusText ||
      !progressFill ||
      !progressSection ||
      !stageStatus ||
      !languageSelect ||
      !languageInput
    ) {
      throw new Error('Не удалось инициализировать управление конвейером');
    }

    this.invoke = invoke;
    this.listen = listen;
    this.resolveFile = resolveFile;
    this.modelSelector = modelSelector;
    this.apiKeyManager = apiKeyManager;

    this.startButton = startBtn as HTMLButtonElement;
    this.statusText = statusText;
    this.progressFill = progressFill;
    this.progressSection = progressSection;
    this.stageStatus = stageStatus;
    this.languageSelect = languageSelect as HTMLSelectElement;
    this.languageInput = languageInput as HTMLInputElement;
    this.persistService = persistService;
  }

  public async initialize() {
    await this.persistService.initialize();
    await this.loadSettingsToUI();
    this.bindSettingsWatchers();
    this.bindLanguageChange();
    this.startButton.addEventListener('click', () => {
      this.startPipeline().catch((error) => {
        this.updateStatus(`Ошибка запуска: ${error}`, 'error');
        this.startButton.disabled = false;
      });
    });

    await this.apiKeyManager.initialize();
    await this.listenForEvents();
    await this.restorePipelineStatus();
  }

  private async loadSettingsToUI() {
    const settings = await this.persistService.getSettings();

    const maxDurationInput = document.getElementById('pipelineMaxDuration') as HTMLInputElement;
    if (maxDurationInput) {
      maxDurationInput.value = settings.maxChunkDuration.toString();
    }

    const silenceDetectionCheckbox = document.getElementById('pipelineSilenceDetection') as HTMLInputElement;
    if (silenceDetectionCheckbox) {
      silenceDetectionCheckbox.checked = settings.useSilenceDetection;
    }

    if (this.modelSelector) {
      this.modelSelector.setModel(settings.model);
    }

    this.languageSelect.value = settings.language;
    if (settings.language === 'custom') {
      this.languageInput.style.display = 'block';
      this.languageInput.value = settings.language;
    }

    const timestampsCheckbox = document.getElementById('pipelineTimestamps') as HTMLInputElement;
    if (timestampsCheckbox) {
      timestampsCheckbox.checked = settings.includeTimestamps;
    }

    const diarizationCheckbox = document.getElementById('pipelineDiarization') as HTMLInputElement;
    if (diarizationCheckbox) {
      diarizationCheckbox.checked = settings.speakerDiarization;
    }

    const outputFormatSelect = document.getElementById('pipelineOutputFormat') as HTMLSelectElement;
    if (outputFormatSelect) {
      outputFormatSelect.value = settings.outputFormat;
    }
  }

  private bindSettingsWatchers() {
    const maxDurationInput = document.getElementById('pipelineMaxDuration') as HTMLInputElement;
    if (maxDurationInput) {
      maxDurationInput.addEventListener('input', () => {
        const value = parseInt(maxDurationInput.value) || 30;
        this.persistService.updateSetting('maxChunkDuration', value, 500);
      });
    }

    const silenceDetectionCheckbox = document.getElementById('pipelineSilenceDetection') as HTMLInputElement;
    if (silenceDetectionCheckbox) {
      silenceDetectionCheckbox.addEventListener('change', () => {
        this.persistService.updateSetting('useSilenceDetection', silenceDetectionCheckbox.checked);
      });
    }

    if (this.modelSelector) {
      this.modelSelector.onModelChange((model) => {
        this.persistService.updateSetting('model', model);
      });
    }

    this.languageSelect.addEventListener('change', () => {
      const value = this.languageSelect.value === 'custom'
        ? this.languageInput.value || 'auto'
        : this.languageSelect.value;
      this.persistService.updateSetting('language', value);
    });

    this.languageInput.addEventListener('input', () => {
      if (this.languageSelect.value === 'custom') {
        this.persistService.updateSetting('language', this.languageInput.value || 'auto', 500);
      }
    });

    const timestampsCheckbox = document.getElementById('pipelineTimestamps') as HTMLInputElement;
    if (timestampsCheckbox) {
      timestampsCheckbox.addEventListener('change', () => {
        this.persistService.updateSetting('includeTimestamps', timestampsCheckbox.checked);
      });
    }

    const diarizationCheckbox = document.getElementById('pipelineDiarization') as HTMLInputElement;
    if (diarizationCheckbox) {
      diarizationCheckbox.addEventListener('change', () => {
        this.persistService.updateSetting('speakerDiarization', diarizationCheckbox.checked);
      });
    }

    const outputFormatSelect = document.getElementById('pipelineOutputFormat') as HTMLSelectElement;
    if (outputFormatSelect) {
      outputFormatSelect.addEventListener('change', () => {
        this.persistService.updateSetting('outputFormat', outputFormatSelect.value);
      });
    }
  }

  private bindLanguageChange() {
    this.languageSelect.addEventListener('change', () => {
      const showInput = this.languageSelect.value === 'custom';
      this.languageInput.style.display = showInput ? 'block' : 'none';
      if (!showInput) {
        this.languageInput.value = '';
      }
    });
  }

  private async listenForEvents() {
    await this.listen('pipeline-event', (event) => {
      this.handlePipelineEvent(event.payload as any);
    });
  }

  private handlePipelineEvent(event: any) {
    if (!event) {
      return;
    }

    if (event.stage && STAGE_LABELS[event.stage]) {
      this.stageStatus.textContent = STAGE_LABELS[event.stage];
    }

    if (event.type === 'stageStarted') {
      this.progressSection.style.display = 'flex';
      this.updateStatus(`Запуск этапа: ${this.describeStage(event.stage)}`, 'info');
    } else if (event.type === 'progress') {
      const percent = Math.min(100, Math.max(0, event.percent ?? 0));
      this.progressFill.setAttribute('style', `width: ${percent.toFixed(1)}%`);
      this.updateStatus(`Выполняется: ${this.describeStage(event.stage)} (${percent.toFixed(1)}%)`, 'info');
    } else if (event.type === 'stageCompleted') {
      this.updateStatus(`Этап завершён: ${this.describeStage(event.stage)}`, 'info');
    } else if (event.type === 'pipelineCompleted') {
      this.progressFill.setAttribute('style', 'width: 100%');
      this.updateStatus(`Конвейер завершён. Файл: ${event.output_path}`, 'success');
      this.startButton.disabled = false;
    } else if (event.type === 'error') {
      this.progressFill.setAttribute('style', 'width: 0');
      this.updateStatus(`Ошибка на этапе ${this.describeStage(event.stage)}: ${event.error}`, 'error');
      this.startButton.disabled = false;
    }
  }

  private describeStage(stage: string): string {
    return STAGE_LABELS[stage] ?? stage;
  }

  private async restorePipelineStatus() {
    try {
      const status = await this.invoke<PipelineStatusResponse>('get_pipeline_status');
      switch (status.state.state) {
        case 'Running': {
          const data = status.state.data;
          const currentStage = data?.current_stage ?? 'pipeline';
          const progress = data?.progress ?? status.overall_progress ?? 0;
          this.progressSection.style.display = 'flex';
          this.progressFill.setAttribute('style', `width: ${progress.toFixed(1)}%`);
          this.stageStatus.textContent = this.describeStage(currentStage);
          this.updateStatus('Конвейер выполняется', 'info');
          this.startButton.disabled = true;
          break;
        }
        case 'Completed': {
          const outputPath = status.state.data?.output_path ?? '';
          if (outputPath) {
            this.progressFill.setAttribute('style', 'width: 100%');
            this.updateStatus(`Последний результат: ${outputPath}`, 'success');
          }
          break;
        }
        case 'Failed': {
          const stage = status.state.data?.stage ?? 'pipeline';
          const error = status.state.data?.error ?? 'Неизвестная ошибка';
          this.updateStatus(`Ошибка на этапе ${this.describeStage(stage)}: ${error}`, 'error');
          break;
        }
        default: {
          this.updateStatus('Конвейер не запущен', 'info');
          break;
        }
      }
    } catch (error) {
      console.error('Не удалось получить состояние конвейера', error);
    }
  }

  private async startPipeline() {
    const filePath = this.resolveFile();
    if (!filePath) {
      this.updateStatus('Выберите файл перед запуском конвейера', 'warning');
      return;
    }

    const config = await this.collectConfig();

    this.startButton.disabled = true;
    this.progressSection.style.display = 'flex';
    this.progressFill.setAttribute('style', 'width: 0');
    this.updateStatus('Инициализация конвейера...', 'info');

    await this.invoke('start_transcription_pipeline', {
      request: {
        filePath,
        config,
      },
    });
  }

  private async collectConfig(): Promise<PipelineConfigDto> {
    const settings = await this.persistService.getSettings();

    const stages = {
      split: settings.stages.split,
      transcribe: settings.stages.transcribe,
      merge: settings.stages.merge,
    };

    const languageValue = this.languageSelect.value === 'custom' ? this.languageInput.value.trim() : this.languageSelect.value;

    return {
      stages,
      autoCleanup: settings.autoCleanup,
      saveIntermediate: settings.saveIntermediate,
      maxChunkDuration: settings.maxChunkDuration * 60,
      outputFormat: settings.outputFormat,
      model: settings.model,
      apiKey: null,
      useSilenceDetection: settings.useSilenceDetection,
      language: languageValue || settings.language || null,
      includeTimestamps: settings.includeTimestamps,
      speakerDiarization: settings.speakerDiarization,
      temperature: settings.temperature,
      contextWindow: settings.contextWindow,
      useCache: settings.useCache,
    };
  }

  private updateStatus(message: string, variant: 'success' | 'info' | 'warning' | 'error') {
    this.statusText.textContent = message;
    this.statusText.className = `pipeline-status pipeline-status-${variant}`;
  }
}
