import { ApiKeyManager } from './ApiKeyManager';
import { ModelSelector } from './ModelSelector';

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
  }

  public async initialize() {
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

    const config = this.collectConfig();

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

  private collectConfig(): PipelineConfigDto {
    const stages = {
      split: (document.getElementById('pipelineStageSplit') as HTMLInputElement)?.checked ?? true,
      transcribe: (document.getElementById('pipelineStageTranscribe') as HTMLInputElement)?.checked ?? true,
      merge: (document.getElementById('pipelineStageMerge') as HTMLInputElement)?.checked ?? true,
    };

    const maxDurationMinutes = Number((document.getElementById('pipelineMaxDuration') as HTMLInputElement)?.value ?? 30);
    const languageValue = this.languageSelect.value === 'custom' ? this.languageInput.value.trim() : this.languageSelect.value;

    return {
      stages,
      autoCleanup: false,
      saveIntermediate: true,
      maxChunkDuration: Math.max(60, maxDurationMinutes * 60),
      outputFormat: 'txt',
      model: this.modelSelector?.getSelectedModel() || 'gemini-2.5-flash',
      apiKey: null,
      useSilenceDetection: (document.getElementById('pipelineSilenceDetection') as HTMLInputElement)?.checked ?? true,
      language: languageValue || null,
      includeTimestamps: (document.getElementById('pipelineIncludeTimestamps') as HTMLInputElement)?.checked ?? true,
      speakerDiarization: (document.getElementById('pipelineSpeakerDiarization') as HTMLInputElement)?.checked ?? false,
      temperature: 0,
      contextWindow: 500,
      useCache: (document.getElementById('pipelineUseCache') as HTMLInputElement)?.checked ?? true,
    };
  }

  private updateStatus(message: string, variant: 'success' | 'info' | 'warning' | 'error') {
    this.statusText.textContent = message;
    this.statusText.className = `pipeline-status pipeline-status-${variant}`;
  }
}
