import './style.css';
import { PersistService } from './services/PersistService';
import type {
  TauriApi,
  TauriDialog,
  TauriListen,
  FileInfo,
  ProcessingProgress,
  SegmentInfo,
  TranscriptionResult,
  FullPipelineResponse,
} from './types';

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

type PipelineStage = 'splitting' | 'transcription' | 'merging';
type StageStatus = 'pending' | 'started' | 'completed' | 'error';

interface PipelineStageEvent {
  stage: string;
  status: string;
  message: string;
}

interface TranscriptionSegmentEvent {
  index: number;
  total: number;
  status: string; // "started" | "completed" | "error"
  text_length: number;
  segment_name: string;
}

interface SegmentStatus {
  index: number;
  name: string;
  status: 'waiting' | 'active' | 'completed' | 'error';
  textLength: number;
  errorDetail?: string;
}

interface AppState {
  selectedFile: string | null;
  lastOutputPath: string | null;
  isPipelineRunning: boolean;
  stages: Record<PipelineStage, StageStatus>;
  segments: SegmentInfo[];
  transcriptions: TranscriptionResult[];
  segmentStatuses: SegmentStatus[];
  hasStoredApiKey: boolean;
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

console.log('Loading Stenograf...');
document.addEventListener('DOMContentLoaded', () => {
  bootstrap();
});

async function bootstrap(): Promise<void> {
  try {
    const { invoke } = (await import('@tauri-apps/api/tauri')) as {
      invoke: TauriApi['invoke'];
    };
    const { open } = (await import('@tauri-apps/api/dialog')) as {
      open: TauriDialog['open'];
    };
    const { listen } = (await import('@tauri-apps/api/event')) as {
      listen: TauriListen;
    };

    const app = new App(invoke, open, listen);
    await app.init();

    if (import.meta.env.DEV) {
      (window as unknown as { app: App }).app = app;
    }
  } catch (error) {
    console.error('Failed to load Tauri API:', error);
    alert('Application load error: ' + error);
  }
}

// ---------------------------------------------------------------------------
// Helper: remove all children of a DOM element safely
// ---------------------------------------------------------------------------
function clearChildren(el: HTMLElement): void {
  while (el.firstChild) {
    el.removeChild(el.firstChild);
  }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

class App {
  private invoke: TauriApi['invoke'];
  private open: TauriDialog['open'];
  private listen: TauriListen;
  private persist: PersistService;
  private saveTimer: number | null = null;
  private unlisteners: Array<() => void> = [];

  private state: AppState = {
    selectedFile: null,
    lastOutputPath: null,
    isPipelineRunning: false,
    stages: {
      splitting: 'pending',
      transcription: 'pending',
      merging: 'pending',
    },
    segments: [],
    transcriptions: [],
    segmentStatuses: [],
    hasStoredApiKey: false,
  };

  constructor(
    invoke: TauriApi['invoke'],
    open: TauriDialog['open'],
    listen: TauriListen,
  ) {
    this.invoke = invoke;
    this.open = open;
    this.listen = listen;
    this.persist = new PersistService();
  }

  // ---- Initialization ---------------------------------------------------

  async init(): Promise<void> {
    await this.persist.initialize();
    await this.loadSettings();
    this.bindFileBlock();
    this.bindAccordion();
    this.bindSettingsWatchers();
    this.bindLaunchBlock();
    await this.checkApiKey();
    await this.listenForEvents();
    this.updateAccordionSummaries();
    this.updateLaunchButton();
    this.setupFileDrop();
    console.log('App initialized');
  }

  // ---- File Block -------------------------------------------------------

  private bindFileBlock(): void {
    const selectBtn = document.getElementById('selectFileBtn') as HTMLButtonElement;
    const clearBtn = document.getElementById('clearStateBtn') as HTMLButtonElement;

    selectBtn.addEventListener('click', () => this.selectFile());
    clearBtn.addEventListener('click', () => this.clearState());
  }

  private async selectFile(): Promise<void> {
    try {
      const selected = await this.open({
        multiple: false,
        filters: [
          {
            name: 'Media files',
            extensions: [
              'mp4', 'avi', 'mov', 'mkv', 'webm', 'flv', 'wmv',
              'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'wma', 'opus',
            ],
          },
        ],
      });

      if (selected && typeof selected === 'string') {
        this.showFileLoading();
        await this.handleFileSelected(selected);
      }
    } catch (error) {
      console.error('File selection error:', error);
      this.showFileLoadingDone();
    }
  }

  private async handleFileSelected(filePath: string): Promise<void> {
    this.state.selectedFile = filePath;
    this.state.lastOutputPath = null;

    // Set default output path to parent folder
    const parentFolder = this.getParentFolder(filePath);
    const outputPathInput = document.getElementById('outputPath') as HTMLInputElement;
    if (parentFolder) {
      outputPathInput.value = parentFolder;
      this.state.lastOutputPath = parentFolder;
    }

    // Set default file name
    const fileNameInput = document.getElementById('outputFileName') as HTMLInputElement;
    const originalName = filePath.split(/[\\/]/).pop() || 'file';
    const nameNoExt = originalName.replace(/\.[^.]+$/, '');
    fileNameInput.value = nameNoExt;

    try {
      const info = await this.invoke<FileInfo>('get_file_info', { path: filePath });

      const nameEl = document.getElementById('fileName')!;
      const durEl = document.getElementById('fileDuration')!;
      const sizeEl = document.getElementById('fileSize')!;
      const infoEl = document.getElementById('fileInfo')!;

      nameEl.textContent = info.name;
      durEl.textContent = info.duration;
      sizeEl.textContent = info.size;
      infoEl.style.display = 'block';

      this.showFileLoadingDone();
      this.checkFFmpegStatus();

      // Show clear button
      const clearBtn = document.getElementById('clearStateBtn')!;
      clearBtn.style.display = 'inline-flex';

      this.updateLaunchButton();
      this.updateAccordionSummaries();
    } catch (error) {
      console.error('Error getting file info:', error);
      this.showFileLoadingDone();
    }
  }

  private showFileLoading(): void {
    const dropIcon = document.getElementById('dropIcon')!;
    const spinner = document.getElementById('loadingSpinner')!;
    const dropText = document.getElementById('dropText')!;
    const selectBtn = document.getElementById('selectFileBtn') as HTMLButtonElement;

    dropIcon.style.display = 'none';
    spinner.style.display = 'block';
    dropText.textContent = 'Анализ файла...';
    selectBtn.disabled = true;
  }

  private showFileLoadingDone(): void {
    const dropIcon = document.getElementById('dropIcon')!;
    const spinner = document.getElementById('loadingSpinner')!;
    const dropText = document.getElementById('dropText')!;
    const selectBtn = document.getElementById('selectFileBtn') as HTMLButtonElement;

    dropIcon.style.display = 'block';
    spinner.style.display = 'none';
    dropText.textContent = 'Перетащите сюда ваш аудио/видео файл';
    selectBtn.disabled = false;
  }

  private checkFFmpegStatus(): void {
    const statusContainer = document.getElementById('ffmpegStatus')!;
    const progressContainer = document.getElementById('ffmpegDownloadProgress')!;
    const readyStatus = document.getElementById('ffmpegReady')!;

    if (progressContainer.style.display !== 'block') {
      statusContainer.style.display = 'block';
      readyStatus.style.display = 'flex';
    }
  }

  private clearState(): void {
    this.state = {
      selectedFile: null,
      lastOutputPath: null,
      isPipelineRunning: false,
      stages: {
        splitting: 'pending',
        transcription: 'pending',
        merging: 'pending',
      },
      segments: [],
      transcriptions: [],
      segmentStatuses: [],
      hasStoredApiKey: this.state.hasStoredApiKey,
    };

    // Reset file block
    document.getElementById('fileInfo')!.style.display = 'none';
    document.getElementById('ffmpegStatus')!.style.display = 'none';
    document.getElementById('clearStateBtn')!.style.display = 'none';
    this.showFileLoadingDone();

    // Reset output settings
    (document.getElementById('outputPath') as HTMLInputElement).value = '';
    (document.getElementById('outputFileName') as HTMLInputElement).value = 'merged_transcription';

    // Hide execution area & footer
    document.getElementById('executionArea')!.style.display = 'none';
    this.hideFooter();

    // Reset exec cards
    ['execSplitting', 'execTranscription', 'execMerging'].forEach((id) => {
      const card = document.getElementById(id)!;
      card.classList.remove('exec-active', 'exec-completed', 'exec-error');
    });

    // Reset progress bars
    ['splitProgressFill', 'transcribeProgressFill', 'mergeProgressFill'].forEach((id) => {
      (document.getElementById(id) as HTMLElement).style.width = '0%';
    });
    ['splitProgressText', 'transcribeProgressText', 'mergeProgressText'].forEach((id) => {
      document.getElementById(id)!.textContent = 'Ожидание...';
    });

    // Hide results
    ['splitResults', 'transcribeResults', 'mergeResults'].forEach((id) => {
      const el = document.getElementById(id)!;
      el.style.display = 'none';
      clearChildren(el);
    });

    // Clear segment progress list
    clearChildren(document.getElementById('segmentProgressList')!);

    // Reset usage displays
    document.getElementById('transcriptionUsage')!.style.display = 'none';
    document.getElementById('finalUsageSummary')!.style.display = 'none';

    this.updateLaunchButton();
  }

  private setupFileDrop(): void {
    this.listen('tauri://file-drop', (event: { payload: string[] }) => {
      const files = event.payload;
      if (!files || files.length === 0) return;

      const mediaExtensions = [
        'mp4', 'avi', 'mov', 'mkv', 'webm', 'flv', 'wmv',
        'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'wma', 'opus',
      ];

      const firstMedia = files.find((f) => {
        const ext = f.split('.').pop()?.toLowerCase() || '';
        return mediaExtensions.includes(ext);
      });

      if (firstMedia) {
        this.showFileLoading();
        this.handleFileSelected(firstMedia).catch((err) => {
          console.error('Drag-drop file error:', err);
          this.showFileLoadingDone();
        });
      }
    });
  }

  // ---- Accordion --------------------------------------------------------

  private bindAccordion(): void {
    const triggers = document.querySelectorAll('.accordion-trigger');
    triggers.forEach((trigger) => {
      trigger.addEventListener('click', () => {
        const section = trigger.closest('.accordion-section');
        if (section) {
          section.classList.toggle('open');
        }
      });
    });
  }

  private updateAccordionSummaries(): void {
    // Split summary
    const maxDur = (document.getElementById('maxDuration') as HTMLInputElement).value;
    const silenceOn = (document.getElementById('silenceDetection') as HTMLInputElement).checked;
    const splitSummary = document.getElementById('splitSummary')!;
    splitSummary.textContent = `${maxDur} мин, тишина: ${silenceOn ? 'вкл' : 'выкл'}`;

    // Transcribe summary
    const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
    const customModelInput = document.getElementById('customModelInput') as HTMLInputElement;
    const modelId = modelSelect.value === 'custom'
      ? (customModelInput.value.trim() || 'custom')
      : modelSelect.value;
    const modelLabel = this.getModelShortLabel(modelId);
    const langSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const langLabel = langSelect.options[langSelect.selectedIndex]?.text || 'авто';
    const timestamps = (document.getElementById('includeTimestamps') as HTMLInputElement).checked;
    const transcribeSummary = document.getElementById('transcribeSummary')!;
    const parts = [modelLabel, langLabel];
    if (timestamps) parts.push('таймкоды');
    const diarizationOn = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;
    if (diarizationOn) {
      const modeSelect = document.getElementById('diarizationModeSelect') as HTMLSelectElement;
      const modeLabel = modeSelect.options[modeSelect.selectedIndex]?.text || '';
      parts.push(modeLabel.toLowerCase());
    }
    const tempVal = parseFloat(
      (document.getElementById('temperatureInput') as HTMLInputElement).value.replace(',', '.')
    ) || 0;
    if (tempVal !== 0) parts.push(`t=${tempVal.toFixed(1)}`);
    transcribeSummary.textContent = parts.join(', ');

    // Export summary
    const formatSelect = document.getElementById('mergeOutputFormat') as HTMLSelectElement;
    const formatLabel = '.' + formatSelect.value;
    const tcSelect = document.getElementById('mergeTimecodeFormat') as HTMLSelectElement;
    const tcLabel = tcSelect.options[tcSelect.selectedIndex]?.text || '';
    const tcShort = tcLabel.split(' ')[0] || tcLabel;
    const exportSummary = document.getElementById('exportSummary')!;
    exportSummary.textContent = `${formatLabel}, ${tcShort}`;
  }

  private getModelShortLabel(modelId: string): string {
    const map: Record<string, string> = {
      'gemini-2.5-flash-lite': 'Flash Lite 2.5',
      'gemini-2.5-flash': 'Flash 2.5',
      'gemini-2.5-pro': 'Pro 2.5',
      'gemini-3.1-flash-lite-preview': 'Flash Lite 3.1',
      'gemini-3-flash-preview': 'Flash 3',
      'gemini-3.1-pro-preview': 'Pro 3.1',
    };
    return map[modelId] || modelId;
  }

  // ---- Settings ---------------------------------------------------------

  private updateDiarizationModeVisibility(): void {
    const diarizationOn = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;
    const modeGroup = document.getElementById('diarizationModeGroup')!;
    modeGroup.style.display = diarizationOn ? '' : 'none';
  }

  private bindSettingsWatchers(): void {
    const ids = [
      'maxDuration',
      'silenceDetection',
      'transcribeLanguageSelect',
      'includeTimestamps',
      'speakerDiarization',
      'mergeOutputFormat',
      'mergeTimecodeFormat',
      'includeExtendedInfo',
      'outputFileName',
    ];

    ids.forEach((id) => {
      const el = document.getElementById(id);
      if (!el) return;

      const eventType = el.tagName === 'SELECT' || el.getAttribute('type') === 'checkbox'
        ? 'change'
        : 'input';

      el.addEventListener(eventType, () => {
        this.updateAccordionSummaries();
        this.saveCurrentSettings();
      });
    });

    // Language select -> show/hide custom input
    const langSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const langInput = document.getElementById('transcribeLanguageInput') as HTMLInputElement;
    langSelect.addEventListener('change', () => {
      langInput.style.display = langSelect.value === 'custom' ? 'block' : 'none';
      if (langSelect.value !== 'custom') langInput.value = '';
    });

    langInput.addEventListener('input', () => {
      this.saveCurrentSettings();
    });

    // Model select -> show/hide custom model input
    const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
    const customModelInput = document.getElementById('customModelInput') as HTMLInputElement;

    modelSelect.addEventListener('change', () => {
      const isCustom = modelSelect.value === 'custom';
      customModelInput.style.display = isCustom ? 'block' : 'none';
      if (!isCustom) {
        this.persist.updateSetting('model', modelSelect.value, 500);
      } else if (customModelInput.value.trim()) {
        this.persist.updateSetting('model', customModelInput.value.trim(), 500);
      }
      this.updateAccordionSummaries();
    });

    customModelInput.addEventListener('input', () => {
      if (customModelInput.value.trim()) {
        this.persist.updateSetting('model', customModelInput.value.trim(), 500);
      }
      this.updateAccordionSummaries();
    });

    // Temperature slider <-> input sync
    const tempRange = document.getElementById('temperatureRange') as HTMLInputElement;
    const tempInput = document.getElementById('temperatureInput') as HTMLInputElement;

    tempRange.addEventListener('input', () => {
      tempInput.value = parseFloat(tempRange.value).toFixed(1);
      this.saveCurrentSettings();
      this.updateAccordionSummaries();
    });

    tempInput.addEventListener('input', () => {
      tempInput.value = tempInput.value.replace(',', '.');
    });

    tempInput.addEventListener('blur', () => {
      let val = parseFloat(tempInput.value.replace(',', '.'));
      if (isNaN(val)) val = 0.0;
      val = Math.round(Math.max(0, Math.min(2, val)) * 10) / 10;
      tempInput.value = val.toFixed(1);
      tempRange.value = val.toString();
      this.saveCurrentSettings();
      this.updateAccordionSummaries();
    });

    // Diarization mode visibility
    document.getElementById('speakerDiarization')!.addEventListener('change', () => {
      this.updateDiarizationModeVisibility();
    });

    document.getElementById('diarizationModeSelect')!.addEventListener('change', () => {
      this.saveCurrentSettings();
      this.updateAccordionSummaries();
    });

    // Output path button
    const selectOutputPathBtn = document.getElementById('selectOutputPathBtn') as HTMLButtonElement;
    selectOutputPathBtn.addEventListener('click', () => this.selectOutputPath());
  }

  private async loadSettings(): Promise<void> {
    const s = await this.persist.getSettings();

    (document.getElementById('maxDuration') as HTMLInputElement).value =
      s.maxChunkDuration.toString();
    (document.getElementById('silenceDetection') as HTMLInputElement).checked =
      s.useSilenceDetection;
    const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
    const customModelInput = document.getElementById('customModelInput') as HTMLInputElement;
    const optionExists = Array.from(modelSelect.options).some(o => o.value === s.model);
    if (optionExists) {
      modelSelect.value = s.model;
      customModelInput.style.display = 'none';
    } else {
      modelSelect.value = 'custom';
      customModelInput.value = s.model;
      customModelInput.style.display = 'block';
    }

    // Language
    const langSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const langInput = document.getElementById('transcribeLanguageInput') as HTMLInputElement;
    const knownLanguages = ['auto', 'ru', 'en', 'custom'];
    if (knownLanguages.includes(s.language)) {
      langSelect.value = s.language;
    } else {
      langSelect.value = 'custom';
      langInput.style.display = 'block';
      langInput.value = s.language;
    }

    (document.getElementById('includeTimestamps') as HTMLInputElement).checked =
      s.includeTimestamps;
    (document.getElementById('speakerDiarization') as HTMLInputElement).checked =
      s.speakerDiarization;
    const tempRange = document.getElementById('temperatureRange') as HTMLInputElement;
    const tempInput = document.getElementById('temperatureInput') as HTMLInputElement;
    tempRange.value = s.temperature.toString();
    tempInput.value = s.temperature.toFixed(1);
    (document.getElementById('diarizationModeSelect') as HTMLSelectElement).value =
      s.diarizationMode || 'universal';
    this.updateDiarizationModeVisibility();
    (document.getElementById('mergeOutputFormat') as HTMLSelectElement).value =
      s.outputFormat;
    (document.getElementById('mergeTimecodeFormat') as HTMLSelectElement).value =
      s.timecodeFormat;
    (document.getElementById('includeExtendedInfo') as HTMLInputElement).checked =
      s.includeExtendedInfo;
  }

  private saveCurrentSettings(): void {
    if (this.saveTimer) clearTimeout(this.saveTimer);
    this.saveTimer = window.setTimeout(() => {
      this.doSaveSettings();
    }, 500);
  }

  private async doSaveSettings(): Promise<void> {
    const langSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const langInput = document.getElementById('transcribeLanguageInput') as HTMLInputElement;
    const language =
      langSelect.value === 'custom'
        ? langInput.value.trim() || 'auto'
        : langSelect.value;

    await this.persist.updateSettings(
      {
        maxChunkDuration: parseInt(
          (document.getElementById('maxDuration') as HTMLInputElement).value,
        ) || 30,
        useSilenceDetection: (document.getElementById('silenceDetection') as HTMLInputElement)
          .checked,
        model: (() => {
          const ms = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
          const ci = document.getElementById('customModelInput') as HTMLInputElement;
          return ms.value === 'custom' ? (ci.value.trim() || 'gemini-2.5-flash') : ms.value;
        })(),
        language,
        includeTimestamps: (document.getElementById('includeTimestamps') as HTMLInputElement)
          .checked,
        speakerDiarization: (document.getElementById('speakerDiarization') as HTMLInputElement)
          .checked,
        temperature: (() => {
          const val = parseFloat(
            (document.getElementById('temperatureInput') as HTMLInputElement).value.replace(',', '.')
          );
          return isNaN(val) ? 0.0 : Math.round(Math.max(0, Math.min(2, val)) * 10) / 10;
        })(),
        diarizationMode: (document.getElementById('diarizationModeSelect') as HTMLSelectElement).value as 'universal' | 'court',
        outputFormat: (document.getElementById('mergeOutputFormat') as HTMLSelectElement).value,
        timecodeFormat: (document.getElementById('mergeTimecodeFormat') as HTMLSelectElement).value,
        includeExtendedInfo: (document.getElementById('includeExtendedInfo') as HTMLInputElement)
          .checked,
      },
      0,
    );
  }

  // ---- Launch Block -----------------------------------------------------

  private bindLaunchBlock(): void {
    const runBtn = document.getElementById('runPipelineBtn') as HTMLButtonElement;
    const saveKeyBtn = document.getElementById('saveApiKeyBtn') as HTMLButtonElement;
    const removeKeyBtn = document.getElementById('removeApiKeyBtn') as HTMLButtonElement;

    runBtn.addEventListener('click', () => this.runPipeline());
    saveKeyBtn.addEventListener('click', () => this.saveApiKey());
    removeKeyBtn.addEventListener('click', () => this.removeApiKey());

    // Also re-check launch button when API key input changes
    const apiInput = document.getElementById('apiKeyInput') as HTMLInputElement;
    apiInput.addEventListener('input', () => this.updateLaunchButton());
  }

  private async checkApiKey(): Promise<void> {
    try {
      const status = await this.invoke<{ stored: boolean; valid: boolean }>(
        'get_api_key_status',
      );
      this.state.hasStoredApiKey = status.stored;
      if (status.stored) {
        this.showApiKeyStatus('API ключ сохранён', 'success');
      }
    } catch (_e) {
      // Key not stored or command unavailable
    }
    this.updateLaunchButton();
  }

  private async saveApiKey(): Promise<void> {
    const input = document.getElementById('apiKeyInput') as HTMLInputElement;
    const key = input.value.trim();
    if (!key) {
      this.showApiKeyStatus('Введите API ключ', 'warning');
      return;
    }
    try {
      await this.invoke('save_api_key', { apiKey: key });
      this.state.hasStoredApiKey = true;
      this.showApiKeyStatus('API ключ сохранён', 'success');
      this.updateLaunchButton();
    } catch (error) {
      this.showApiKeyStatus('Ошибка сохранения: ' + error, 'error');
    }
  }

  private async removeApiKey(): Promise<void> {
    try {
      await this.invoke('remove_api_key');
      (document.getElementById('apiKeyInput') as HTMLInputElement).value = '';
      this.state.hasStoredApiKey = false;
      this.showApiKeyStatus('API ключ удалён', 'warning');
      this.updateLaunchButton();
    } catch (error) {
      this.showApiKeyStatus('Ошибка удаления: ' + error, 'error');
    }
  }

  private apiKeyStatusTimer: ReturnType<typeof setTimeout> | null = null;

  private showApiKeyStatus(message: string, variant: 'success' | 'warning' | 'error'): void {
    const el = document.getElementById('apiKeyStatus')!;
    el.className = `status status-${variant}`;
    el.textContent = message;
    el.style.display = 'flex';

    if (this.apiKeyStatusTimer) clearTimeout(this.apiKeyStatusTimer);
    this.apiKeyStatusTimer = setTimeout(() => {
      el.style.display = 'none';
      this.apiKeyStatusTimer = null;
    }, 4000);
  }

  private updateLaunchButton(): void {
    const btn = document.getElementById('runPipelineBtn') as HTMLButtonElement;
    const hasFile = !!this.state.selectedFile;
    const apiInput = document.getElementById('apiKeyInput') as HTMLInputElement;
    const hasKey = apiInput.value.trim().length > 0 || this.state.hasStoredApiKey;
    btn.disabled = !hasFile || !hasKey || this.state.isPipelineRunning;
  }

  // ---- Pipeline ---------------------------------------------------------

  private async runPipeline(): Promise<void> {
    if (!this.state.selectedFile) return;

    const btn = document.getElementById('runPipelineBtn') as HTMLButtonElement;
    btn.disabled = true;
    this.state.isPipelineRunning = true;

    // Collect settings from DOM
    const maxDuration = parseInt(
      (document.getElementById('maxDuration') as HTMLInputElement).value,
    ) || 30;
    const useSilenceDetection = (document.getElementById('silenceDetection') as HTMLInputElement)
      .checked;
    const modelSelectEl = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
    const customModelInputEl = document.getElementById('customModelInput') as HTMLInputElement;
    const model = modelSelectEl.value === 'custom' ? customModelInputEl.value.trim() : modelSelectEl.value;

    if (!model) {
      btn.disabled = false;
      this.state.isPipelineRunning = false;
      alert('Введите ID модели в поле Custom model');
      return;
    }

    const langSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const langInput = document.getElementById('transcribeLanguageInput') as HTMLInputElement;
    const language =
      langSelect.value === 'custom'
        ? langInput.value.trim() || 'auto'
        : langSelect.value;

    const includeTimestamps = (document.getElementById('includeTimestamps') as HTMLInputElement)
      .checked;
    const speakerDiarization = (document.getElementById('speakerDiarization') as HTMLInputElement)
      .checked;
    const temperature = Math.round(
      Math.max(0, Math.min(2, parseFloat(
        (document.getElementById('temperatureInput') as HTMLInputElement).value.replace(',', '.')
      ) || 0.0)) * 10
    ) / 10;
    const diarizationMode = (document.getElementById('diarizationModeSelect') as HTMLSelectElement).value;
    const outputFormat = (document.getElementById('mergeOutputFormat') as HTMLSelectElement).value;
    const timecodeFormat = (document.getElementById('mergeTimecodeFormat') as HTMLSelectElement)
      .value;
    const includeExtendedInfo = (document.getElementById('includeExtendedInfo') as HTMLInputElement)
      .checked;

    let outputPath = (document.getElementById('outputPath') as HTMLInputElement).value.trim();
    if (!outputPath) {
      outputPath = this.getParentFolder(this.state.selectedFile);
      (document.getElementById('outputPath') as HTMLInputElement).value = outputPath;
      this.state.lastOutputPath = outputPath;
    }
    const fileName =
      (document.getElementById('outputFileName') as HTMLInputElement).value.trim() ||
      'merged_transcription';

    // Reset stage states
    this.state.stages = {
      splitting: 'pending',
      transcription: 'pending',
      merging: 'pending',
    };
    this.state.segmentStatuses = [];

    // Show execution area + footer
    document.getElementById('executionArea')!.style.display = 'block';
    this.showFooter();

    // Reset exec cards
    ['execSplitting', 'execTranscription', 'execMerging'].forEach((id) => {
      const card = document.getElementById(id)!;
      card.classList.remove('exec-active', 'exec-completed', 'exec-error');
    });

    // Reset progress bars & text
    ['splitProgressFill', 'transcribeProgressFill', 'mergeProgressFill'].forEach((id) => {
      (document.getElementById(id) as HTMLElement).style.width = '0%';
    });
    document.getElementById('splitProgressText')!.textContent = 'Ожидание...';
    document.getElementById('transcribeProgressText')!.textContent = 'Ожидание...';
    document.getElementById('mergeProgressText')!.textContent = 'Ожидание...';

    // Hide results
    ['splitResults', 'transcribeResults', 'mergeResults'].forEach((id) => {
      const el = document.getElementById(id)!;
      el.style.display = 'none';
      clearChildren(el);
    });
    clearChildren(document.getElementById('segmentProgressList')!);

    // Reset usage displays
    document.getElementById('transcriptionUsage')!.style.display = 'none';
    document.getElementById('finalUsageSummary')!.style.display = 'none';

    // Reset footer
    ['footerSplitting', 'footerTranscription', 'footerMerging'].forEach((id) => {
      const stage = document.getElementById(id)!;
      stage.classList.remove('stage-active', 'stage-completed', 'stage-error');
    });
    ['connectorSplitTranscribe', 'connectorTranscribeMerge'].forEach((id) => {
      document.getElementById(id)!.classList.remove('filled');
    });

    try {
      const result = await this.invoke<FullPipelineResponse>(
        'run_full_transcription_pipeline',
        {
          request: {
            file_path: this.state.selectedFile,
            max_duration: maxDuration * 60,
            use_silence_detection: useSilenceDetection,
            model,
            language,
            include_timestamps: includeTimestamps,
            speaker_diarization: speakerDiarization,
            temperature,
            diarization_mode: diarizationMode,
            output_format: outputFormat,
            timecode_format: timecodeFormat,
            include_extended_info: includeExtendedInfo,
            output_path: outputPath,
            file_name: fileName,
          },
        },
      );

      this.onPipelineComplete(result);
    } catch (error) {
      console.error('Pipeline error:', error);
      this.state.isPipelineRunning = false;
      btn.disabled = false;
      this.updateLaunchButton();

      // Show error on whichever stage was last active
      const activeStage = (Object.entries(this.state.stages) as [PipelineStage, StageStatus][])
        .find(([, s]) => s === 'started');
      if (activeStage) {
        this.setStageStatus(activeStage[0], 'error');
      }

      const errorMsg = error instanceof Error ? error.message : String(error);
      // Show error in merge results area as a fallback
      const mergeResults = document.getElementById('mergeResults')!;
      mergeResults.style.display = 'block';
      clearChildren(mergeResults);
      const errDiv = document.createElement('div');
      errDiv.className = 'status status-error';
      errDiv.textContent = 'Ошибка: ' + errorMsg;
      mergeResults.appendChild(errDiv);
    }
  }

  private onPipelineComplete(result: FullPipelineResponse): void {
    this.state.isPipelineRunning = false;
    this.state.segments = result.segments || [];
    this.state.transcriptions = result.transcriptions || [];

    // Render split results
    if (this.state.segments.length > 0) {
      const splitResults = document.getElementById('splitResults')!;
      splitResults.style.display = 'block';
      clearChildren(splitResults);
      this.state.segments.forEach((seg, idx) => {
        const item = document.createElement('div');
        item.style.cssText =
          'display: flex; justify-content: space-between; padding: 6px 0; border-bottom: 1px solid var(--border-color);';
        const rawName = seg.path
          ? seg.path.split(/[\\/]/).pop() || `segment_${idx + 1}`
          : `segment_${idx + 1}`;
        const nameSpan = document.createElement('span');
        nameSpan.textContent = rawName;
        nameSpan.style.color = 'var(--text-primary)';
        const durSpan = document.createElement('span');
        durSpan.textContent = seg.duration || '';
        durSpan.style.color = 'var(--text-muted)';
        item.appendChild(nameSpan);
        item.appendChild(durSpan);
        splitResults.appendChild(item);
      });
    }

    // Render transcription results
    if (this.state.transcriptions.length > 0) {
      const transcribeResults = document.getElementById('transcribeResults')!;
      transcribeResults.style.display = 'block';
      clearChildren(transcribeResults);
      this.state.transcriptions.forEach((tr, idx) => {
        const item = document.createElement('div');
        item.style.cssText =
          'display: flex; justify-content: space-between; padding: 6px 0; border-bottom: 1px solid var(--border-color);';
        const rawName = tr.path
          ? tr.path.split(/[\\/]/).pop() || `transcription_${idx + 1}`
          : `transcription_${idx + 1}`;
        const nameSpan = document.createElement('span');
        nameSpan.textContent = rawName;
        nameSpan.style.color = 'var(--text-primary)';
        const infoSpan = document.createElement('span');
        infoSpan.textContent = tr.text
          ? `${tr.text.length} символов`
          : '';
        infoSpan.style.color = 'var(--text-muted)';
        item.appendChild(nameSpan);
        item.appendChild(infoSpan);
        transcribeResults.appendChild(item);
      });
    }

    // Display final usage summary
    if (result.usage_summary) {
      const u = result.usage_summary;
      const el = document.getElementById('finalUsageSummary')!;
      el.style.display = 'block';
      el.textContent = `Токены: ${u.totalTokens.toLocaleString()} (prompt: ${u.promptTokens.toLocaleString()} / completion: ${u.completionTokens.toLocaleString()}) | ~$${u.estimatedCostUsd.toFixed(4)}`;
    }

    // Render merge results with output path
    if (result.final_output) {
      const mergeResults = document.getElementById('mergeResults')!;
      mergeResults.style.display = 'block';
      clearChildren(mergeResults);

      const pathDiv = document.createElement('div');
      pathDiv.style.cssText = 'margin-bottom: 12px;';

      const label = document.createElement('span');
      label.style.color = 'var(--text-muted)';
      label.textContent = 'Файл сохранён: ';

      const value = document.createElement('span');
      value.style.cssText = 'color: var(--text-primary); word-break: break-all;';
      value.textContent = result.final_output;

      pathDiv.appendChild(label);
      pathDiv.appendChild(value);
      mergeResults.appendChild(pathDiv);

      // Open folder button
      const openBtn = document.createElement('button');
      openBtn.className = 'btn btn-secondary btn-small';
      openBtn.textContent = 'Открыть папку';
      const finalOutput = result.final_output;
      openBtn.addEventListener('click', () => {
        const folder = this.getParentFolder(finalOutput);
        this.invoke('open_folder', { path: folder }).catch(() => {
          navigator.clipboard.writeText(finalOutput);
        });
      });
      mergeResults.appendChild(openBtn);

      this.state.lastOutputPath = this.getParentFolder(result.final_output);
    }

    // Mark final stage statuses based on actual result
    // Only override stages that haven't already been marked by backend events
    this.setStageStatus('splitting', 'completed');
    this.setStageStatus('transcription', result.success ? 'completed' : 'error');

    this.updateLaunchButton();
  }

  // ---- Events -----------------------------------------------------------

  private async listenForEvents(): Promise<void> {
    // Clean up any existing listeners (e.g. during HMR)
    for (const unlisten of this.unlisteners) unlisten();
    this.unlisteners = [];

    // Pipeline stage events
    this.unlisteners.push(await this.listen<PipelineStageEvent>('pipeline-stage', (event) => {
      const data = event.payload;
      const stage = data.stage as PipelineStage;
      const status = data.status as StageStatus;
      this.setStageStatus(stage, status);

      // Update progress text
      if (stage === 'splitting') {
        document.getElementById('splitProgressText')!.textContent = data.message;
      } else if (stage === 'transcription') {
        document.getElementById('transcribeProgressText')!.textContent = data.message;
      } else if (stage === 'merging') {
        document.getElementById('mergeProgressText')!.textContent = data.message;
      }
    }));

    // Per-segment transcription progress
    this.unlisteners.push(await this.listen<TranscriptionSegmentEvent>(
      'transcription-segment-progress',
      (event) => {
        this.updateSegmentProgress(event.payload);
      },
    ));

    // Live usage updates (tokens + cost)
    this.unlisteners.push(await this.listen<{
      totalTokens: number;
      estimatedCostUsd: number;
      chunksCompleted: number;
      chunksTotal: number;
    }>(
      'transcription-usage-update',
      (event) => {
        const { totalTokens, estimatedCostUsd } = event.payload;
        const usageEl = document.getElementById('transcriptionUsage')!;
        usageEl.style.display = 'block';
        document.getElementById('usageTokens')!.textContent =
          `Токены: ${totalTokens.toLocaleString()}`;
        document.getElementById('usageCost')!.textContent =
          `~$${estimatedCostUsd.toFixed(4)}`;
      },
    ));

    // Generic processing progress (route to the currently active stage's bar)
    this.unlisteners.push(await this.listen<ProcessingProgress>('processing-progress', (event) => {
      const { progress, message } = event.payload;

      // Determine target by which stage is currently 'started' (set by pipeline-stage events)
      const fillId =
        this.state.stages.merging === 'started' ? 'mergeProgressFill'
        : this.state.stages.transcription === 'started' ? 'transcribeProgressFill'
        : 'splitProgressFill';
      const textId =
        this.state.stages.merging === 'started' ? 'mergeProgressText'
        : this.state.stages.transcription === 'started' ? 'transcribeProgressText'
        : 'splitProgressText';

      (document.getElementById(fillId) as HTMLElement).style.width =
        `${Math.min(100, progress)}%`;
      document.getElementById(textId)!.textContent = message;
    }));

    // FFmpeg download progress
    this.unlisteners.push(await this.listen<ProcessingProgress>('ffmpeg-download-progress', (event) => {
      const { progress, message } = event.payload;
      const statusContainer = document.getElementById('ffmpegStatus')!;
      const progressContainer = document.getElementById('ffmpegDownloadProgress')!;
      const progressFill = document.getElementById('ffmpegProgressFill')!;
      const progressText = document.getElementById('ffmpegProgressText')!;
      const readyStatus = document.getElementById('ffmpegReady')!;

      statusContainer.style.display = 'block';

      if (progress < 100) {
        progressContainer.style.display = 'block';
        readyStatus.style.display = 'none';
        progressFill.style.width = `${progress}%`;
        progressText.textContent = message;
      } else {
        setTimeout(() => {
          progressContainer.style.display = 'none';
          readyStatus.style.display = 'flex';
        }, 1000);
      }
    }));
  }

  // ---- Stage Management -------------------------------------------------

  private setStageStatus(stage: PipelineStage, status: StageStatus): void {
    this.state.stages[stage] = status;

    // Fill progress bar to 100% when stage completes
    if (status === 'completed' || status === 'error') {
      const fillMap: Record<PipelineStage, string> = {
        splitting: 'splitProgressFill',
        transcription: 'transcribeProgressFill',
        merging: 'mergeProgressFill',
      };
      (document.getElementById(fillMap[stage]) as HTMLElement).style.width = '100%';
    }

    // Update exec card
    const cardMap: Record<PipelineStage, string> = {
      splitting: 'execSplitting',
      transcription: 'execTranscription',
      merging: 'execMerging',
    };
    const card = document.getElementById(cardMap[stage])!;
    card.classList.remove('exec-active', 'exec-completed', 'exec-error');
    if (status === 'started') card.classList.add('exec-active');
    else if (status === 'completed') card.classList.add('exec-completed');
    else if (status === 'error') card.classList.add('exec-error');

    // Update footer
    this.updateFooter(stage, status);
  }

  // ---- Segment Progress -------------------------------------------------

  private updateSegmentProgress(data: TranscriptionSegmentEvent): void {
    const { index, total, status, text_length, segment_name: segName } = data;

    // Initialize segment statuses if needed
    if (this.state.segmentStatuses.length < total) {
      this.state.segmentStatuses = Array.from({ length: total }, (_, i) => ({
        index: i,
        name: `Сегмент ${i + 1}`,
        status: 'waiting' as const,
        textLength: 0,
      }));
    }

    // Update specific segment
    const seg = this.state.segmentStatuses[index];
    if (seg) {
      seg.name = segName || `Сегмент ${index + 1}`;
      if (status === 'started') seg.status = 'active';
      else if (status === 'completed') {
        seg.status = 'completed';
        seg.textLength = text_length;
      } else if (status.startsWith('error')) {
        seg.status = 'error';
        // Extract error details if present (format: "error: description")
        const errorDetail = status.startsWith('error: ') ? status.slice(7) : '';
        if (errorDetail) seg.errorDetail = errorDetail;
      }
    }

    // Update transcription progress text & bar
    const completedCount = this.state.segmentStatuses.filter(
      (s) => s.status === 'completed',
    ).length;
    const progressText = document.getElementById('transcribeProgressText')!;
    progressText.textContent = `Получена транскрипция ${completedCount} из ${total}`;

    const progressPercent = total > 0 ? (completedCount / total) * 100 : 0;
    (document.getElementById('transcribeProgressFill') as HTMLElement).style.width =
      `${progressPercent}%`;

    // Render segment list
    const container = document.getElementById('segmentProgressList')!;
    this.renderSegmentList(container);
  }

  private renderSegmentList(container: HTMLElement): void {
    clearChildren(container);

    this.state.segmentStatuses.forEach((seg) => {
      const item = document.createElement('div');
      item.className = `segment-progress-item seg-${seg.status}`;

      const icon = document.createElement('span');
      icon.className = 'seg-icon';
      if (seg.status === 'completed') icon.textContent = '\u2713'; // checkmark
      else if (seg.status === 'active') icon.textContent = '\u25CF'; // filled circle
      else if (seg.status === 'error') icon.textContent = '\u2717'; // x mark
      else icon.textContent = '\u25CB'; // open circle

      const name = document.createElement('span');
      name.className = 'seg-name';
      name.textContent = seg.name;

      const statusText = document.createElement('span');
      statusText.className = 'seg-status';
      if (seg.status === 'completed' && seg.textLength > 0) {
        statusText.textContent = `${seg.textLength} симв.`;
      } else if (seg.status === 'active') {
        statusText.textContent = 'обработка...';
      } else if (seg.status === 'error') {
        statusText.textContent = seg.errorDetail ? `ошибка: ${seg.errorDetail}` : 'ошибка';
        statusText.title = seg.errorDetail || '';
      }

      item.appendChild(icon);
      item.appendChild(name);
      item.appendChild(statusText);
      container.appendChild(item);
    });
  }

  // ---- Footer -----------------------------------------------------------

  private showFooter(): void {
    document.getElementById('pipelineFooter')!.classList.add('visible');
    document.body.classList.add('footer-active');
  }

  private hideFooter(): void {
    document.getElementById('pipelineFooter')!.classList.remove('visible');
    document.body.classList.remove('footer-active');
  }

  private updateFooter(stage: PipelineStage, status: StageStatus): void {
    const footerMap: Record<PipelineStage, string> = {
      splitting: 'footerSplitting',
      transcription: 'footerTranscription',
      merging: 'footerMerging',
    };

    const stageEl = document.getElementById(footerMap[stage])!;
    stageEl.classList.remove('stage-active', 'stage-completed', 'stage-error');

    if (status === 'started') {
      stageEl.classList.add('stage-active');
    } else if (status === 'completed') {
      stageEl.classList.add('stage-completed');

      // Fill the connector leading TO this stage
      if (stage === 'transcription') {
        document.getElementById('connectorSplitTranscribe')!.classList.add('filled');
      } else if (stage === 'merging') {
        document.getElementById('connectorTranscribeMerge')!.classList.add('filled');
      }
    } else if (status === 'error') {
      stageEl.classList.add('stage-error');
    }
  }

  // ---- Utilities --------------------------------------------------------

  private async selectOutputPath(): Promise<void> {
    try {
      const selected = await this.open({
        directory: true,
        multiple: false,
        defaultPath: this.state.lastOutputPath || undefined,
      });
      if (selected && typeof selected === 'string') {
        this.state.lastOutputPath = selected;
        (document.getElementById('outputPath') as HTMLInputElement).value = selected;
      }
    } catch (error) {
      console.error('Folder selection error:', error);
    }
  }

  private getParentFolder(filePath: string): string {
    const lastBackslash = filePath.lastIndexOf('\\');
    const lastForwardSlash = filePath.lastIndexOf('/');
    const lastSlash = Math.max(lastBackslash, lastForwardSlash);
    if (lastSlash === -1) return filePath;
    return filePath.substring(0, lastSlash);
  }
}
