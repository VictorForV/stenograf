
import './style.css';
import { ApiKeyManager } from './components/ApiKeyManager';
import { ModelSelector } from './components/ModelSelector';
import { PipelineControl } from './components/PipelineControl';
import { PersistService } from './services/PersistService';
import { escapeHtml } from './utils/escapeHtml';
import type {
  TauriApi,
  TauriDialog,
  TauriListen,
  FileInfo,
  ProcessingProgress,
  ProcessingResult,
  SegmentInfo,
  TranscriptionResult,
  TranscribeSegmentsResponse,
  FullPipelineResponse
} from './types';

interface TranscriptionFileEntry {
  path: string;
  name: string;
  text?: string;
  startTime?: number;
  segmentIndex?: number;
  confidence?: number;
}

interface RestoreStateResponse {
  success: boolean;
  segments: SegmentInfo[];
  transcriptions: TranscriptionResult[];
  working_directory: string;
  message: string;
}

interface UIState {
  selectedFile: string | null;
  transcriptionFiles: TranscriptionFileEntry[];
  isProcessing: boolean;
  currentStage: string | null;
  progress: number;
  lastOutputPath: string | null;
  audioSegments: SegmentInfo[];
  workingDirectory: string | null;
  currentStep: number;
  stepStatuses: {
    [key: number]: 'pending' | 'active' | 'completed' | 'error'
  };
}

// Add loading indicator
console.log('Загрузка Помощника транскрипции...');
document.addEventListener('DOMContentLoaded', () => {
  console.log('DOM загружен, запуск приложения...');
  initApp();
});

async function initApp() {
  try {
    console.log('🚀 Starting app initialization...');
    const { invoke } = await import('@tauri-apps/api/tauri') as { invoke: TauriApi['invoke'] };
    const { open } = await import('@tauri-apps/api/dialog') as { open: TauriDialog['open'] };
    const { listen } = await import('@tauri-apps/api/event') as { listen: TauriListen };
    
    console.log('✅ API Tauri успешно загружены');
    console.log('🏗️ Creating TranscriptionAssistant instance...');
    const app = new TranscriptionAssistant(invoke, open, listen);
    if (import.meta.env.DEV) {
      (window as unknown as { app: TranscriptionAssistant }).app = app;
    }

    console.log('🧠 Initializing pipeline controls...');
    // Попробуем найти элемент селектора модели, но не будем падать если его нет
    let modelSelector: ModelSelector | null = null;
    try {
      modelSelector = new ModelSelector('transcribeModelSelect');
    } catch (error) {
      console.warn('ModelSelector не найден, будет инициализирован позже:', error);
    }

    const pipelineStartBtn = document.getElementById('pipelineStartBtn');
    if (pipelineStartBtn) {
      try {
        const persistService = new PersistService();
        const apiKeyManager = new ApiKeyManager(invoke);
        const pipelineControl = new PipelineControl(
          invoke,
          listen,
          () => app.getSelectedFile(),
          modelSelector,
          apiKeyManager,
          persistService,
        );
        await pipelineControl.initialize();
      } catch (pipelineError) {
        console.warn('Pipeline UI initialization skipped:', pipelineError);
      }
    } else {
      console.info('Pipeline controls not detected in DOM, skipping initialization');
    }
    console.log('✅ App initialization complete');
  } catch (error) {
    console.error('❌ Не удалось загрузить API Tauri:', error);
    alert('Ошибка загрузки приложения: ' + error);
  }
}

class TranscriptionAssistant {
  private state: UIState = {
    selectedFile: null,
    transcriptionFiles: [],
    isProcessing: false,
    currentStage: null,
    progress: 0,
    lastOutputPath: null,
    audioSegments: [],
    workingDirectory: null,
    currentStep: 1,
    stepStatuses: {
      1: 'pending',
      2: 'pending',
      3: 'pending',
      4: 'pending'
    }
  };

  private invoke: TauriApi['invoke'];
  private open: TauriDialog['open'];
  private listen: TauriListen;
  private hasStoredApiKey: boolean = false;

  constructor(
    invoke: TauriApi['invoke'],
    open: TauriDialog['open'],
    listen: TauriListen
  ) {
    this.invoke = invoke;
    this.open = open;
    this.listen = listen;
    this.initializeSteps();
    this.initializeEventListeners();
    this.setupTauriEventListeners();
    this.checkStoredApiKey();
  }

  private async checkStoredApiKey() {
    try {
      const status = await this.invoke<{ stored: boolean; valid: boolean }>('get_api_key_status');
      this.hasStoredApiKey = status.stored;
      if (status.stored) {
        this.showApiKeyStatus('API ключ сохранён', 'success');
      }
      this.checkTranscriptionReadiness();
    } catch (error) {
      // Ignore — key not stored or command not available
    }
  }

  private initializeSteps() {
    this.setStepStatus(1, 'pending');
    this.setStepStatus(2, 'pending');
    this.setStepStatus(3, 'pending');
    this.setStepStatus(4, 'pending');
  }

  private initializeEventListeners() {
    console.log('🔧 Initializing event listeners...');
    
    // Пошаговый интерфейс - Раздел 1
    const selectFileBtn = document.getElementById('selectFileBtn')!;

    // Пошаговый интерфейс - Раздел 2
    const startSplittingBtn = document.getElementById('startSplittingBtn')!;

    // Пошаговый интерфейс - Раздел 3
    const saveApiKeyBtn = document.getElementById('saveApiKeyBtn')!;
    const transcribeAllBtn = document.getElementById('transcribeAllBtn')!;
    const transcribeSelectedBtn = document.getElementById('transcribeSelectedBtn')!;

    // Пошаговый интерфейс - Раздел 4
    const mergeBtn = document.getElementById('mergeBtn')!;
    const previewBtn = document.getElementById('previewBtn')!;
    const selectOutputPathBtn = document.getElementById('selectOutputPathBtn')!;

    // Главная кнопка полного пайплайна
    const runFullPipelineBtn = document.getElementById('runFullPipelineBtn')!;
    const clearStateBtn = document.getElementById('clearStateBtn')!;

    // Элементы форматирования и экспорта (совместимость)
    const timecodeFormat = document.getElementById('mergeTimecodeFormat') as HTMLSelectElement;
    const fileDropZone = document.getElementById('fileDropZone')!;

    console.log('🔧 Elements found:');
    console.log('- fileDropZone:', fileDropZone ? 'found' : 'NOT FOUND');

    // Пошаговый интерфейс - обработчики событий
    selectFileBtn.addEventListener('click', this.selectFile.bind(this));
    startSplittingBtn.addEventListener('click', this.startSplitting.bind(this));
    saveApiKeyBtn.addEventListener('click', this.saveApiKey.bind(this));
    const removeApiKeyBtn = document.getElementById('removeApiKeyBtn');
    if (removeApiKeyBtn) {
      removeApiKeyBtn.addEventListener('click', this.removeApiKey.bind(this));
    }
    transcribeAllBtn.addEventListener('click', this.transcribeAllSegments.bind(this));
    transcribeSelectedBtn.addEventListener('click', this.transcribeSelectedSegments.bind(this));
    mergeBtn.addEventListener('click', this.mergeTranscriptions.bind(this));
    previewBtn.addEventListener('click', this.previewMergedTranscription.bind(this));
    selectOutputPathBtn.addEventListener('click', this.selectOutputPath.bind(this));
    runFullPipelineBtn.addEventListener('click', this.runFullPipeline.bind(this));
    clearStateBtn.addEventListener('click', this.clearState.bind(this));
    if (timecodeFormat) {
      timecodeFormat.addEventListener('change', this.handleTimecodeFormatChange.bind(this));
    }

    // Setup Tauri file drop listeners
    console.log('🔧 Setting up Tauri file drop listeners...');
    this.setupTauriFileDrop();
    
    console.log('✅ Event listeners initialization complete');
  }

  public getSelectedFile(): string | null {
    return this.state.selectedFile;
  }

  private async setupTauriEventListeners() {
    await this.listen('processing-progress', (event: { payload: ProcessingProgress }) => {
      this.updateProgress(event.payload.progress, event.payload.message);
    });

    await this.listen('processing-complete', (event: { payload: ProcessingResult }) => {
      this.onProcessingComplete(event.payload);
    });

    await this.listen('ffmpeg-download-progress', (event: { payload: ProcessingProgress }) => {
      this.updateFFmpegDownloadProgress(event.payload.progress, event.payload.message);
    });
  }

  private async selectFile() {
    try {
      const selected = await this.open({
        multiple: false,
        filters: [{
          name: 'Медиа файлы',
          extensions: ['mp4', 'avi', 'mov', 'mkv', 'webm', 'flv', 'wmv', 'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'wma', 'opus']
        }]
      });

      if (selected && typeof selected === 'string') {
        // Show loading state
        this.showFileLoadingState(true);

        this.state.selectedFile = selected;
        this.state.lastOutputPath = null;

        const outputPathInput = document.getElementById('outputPath') as HTMLInputElement | null;
        if (outputPathInput) {
          outputPathInput.value = '';
        }

        const defaultDirectory = this.getParentFolder(selected);
        if (defaultDirectory && outputPathInput) {
          outputPathInput.value = defaultDirectory;
          this.state.lastOutputPath = defaultDirectory;
        }

        const fileNameInput = document.getElementById('outputFileName') as HTMLInputElement | null;
        if (fileNameInput) {
          const originalFileName = this.getFileName(selected);
          const fileNameWithoutExt = originalFileName.replace(/\.[^.]+$/, '');
          fileNameInput.value = fileNameWithoutExt;
        }

        await this.displayFileInfo(selected);
        this.setStepStatus(1, 'completed');
        this.enableStep(2);
        (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = false;

        await this.restoreStateIfAvailable(selected);
      }
    } catch (error) {
      console.error('Ошибка выбора файла:', error);
      this.showFileLoadingState(false);
    }
  }

  private async restoreStateIfAvailable(filePath: string) {
    try {
      console.log('Attempting to restore state for:', filePath);
      const result = await this.invoke<RestoreStateResponse>('restore_pipeline_state', { filePath });

      if (result.success) {
        console.log('State restored:', result.message);

        if (result.segments && result.segments.length > 0) {
          this.state.audioSegments = result.segments;
          this.state.workingDirectory = result.working_directory;

          const resultsDiv = document.getElementById('splittingResults')!;
          resultsDiv.style.display = 'block';
          const segmentsList = document.getElementById('segmentsList')!;
          this.populateSegmentsList(segmentsList);

          this.setStepStatus(2, 'completed');
          this.enableStep(3);
        }

        if (result.transcriptions && result.transcriptions.length > 0) {
          this.state.transcriptionFiles = result.transcriptions.map(t => ({
            path: t.path,
            name: this.getFileName(t.path),
            text: t.text,
            startTime: t.start_time,
            segmentIndex: t.segment_index,
            confidence: t.confidence
          }));

          const transcribeResultsDiv = document.getElementById('transcribeResults')!;
          transcribeResultsDiv.style.display = 'block';
          const transcriptionList = document.getElementById('transcriptionList')!;
          this.populateTranscriptionList(transcriptionList);

          this.setStepStatus(3, 'completed');
          this.enableStep(4);
          this.updateTranscriptionControls();
          this.setDefaultOutputPath();
        }

        this.showApiKeyStatus(`Восстановлено из предыдущей сессии: ${result.message}`, 'info');
      } else {
        console.log('No previous state found');
      }
    } catch (error) {
      console.warn('Could not restore state:', error);
    }
  }

  private async displayFileInfo(filePath: string) {
    try {
      const fileInfo = await this.invoke<FileInfo>('get_file_info', { path: filePath });
      const fileName = document.getElementById('fileName')!;
      const fileDuration = document.getElementById('fileDuration')!;
      const fileSize = document.getElementById('fileSize')!;
      const fileInfoDiv = document.getElementById('fileInfo')!;

      fileName.textContent = fileInfo.name;
      fileDuration.textContent = fileInfo.duration;
      fileSize.textContent = fileInfo.size;
      fileInfoDiv.style.display = 'block';
      
      // Hide loading state and show success
      this.showFileLoadingState(false);
      this.showFileSuccessState();
      
      // If FFmpeg was already installed, show ready status
      this.checkFFmpegStatus();
    } catch (error) {
      console.error('Ошибка получения информации о файле:', error);
      // Hide loading state and show error
      this.showFileLoadingState(false);
      this.showFileErrorState('Ошибка анализа файла. Попробуйте еще раз.');
    }
  }

  private checkFFmpegStatus() {
    // If no download progress was shown, FFmpeg is already available
    const statusContainer = document.getElementById('ffmpegStatus')!;
    const progressContainer = document.getElementById('ffmpegDownloadProgress')!;
    const readyStatus = document.getElementById('ffmpegReady')!;
    
    if (progressContainer.style.display !== 'block') {
      statusContainer.style.display = 'block';
      readyStatus.style.display = 'flex';
    }
  }


  private updateProgress(progress: number, message: string) {
    // Determine which progress bar to update based on message content
    const lowerMessage = message.toLowerCase();
    const isTranscribing = lowerMessage.includes('транскриб') || lowerMessage.includes('transcrib');

    // Try specific progress bars first, then fall back
    let fillId: string;
    let textId: string;

    if (isTranscribing) {
      fillId = 'transcribeProgressFill';
      textId = 'transcribeProgressText';
    } else {
      fillId = 'splittingProgressFill';
      textId = 'splittingProgressText';
    }

    const progressFill = document.getElementById(fillId);
    const progressText = document.getElementById(textId);

    if (progressFill) {
      (progressFill as HTMLElement).style.width = `${Math.min(100, progress)}%`;
    }
    if (progressText) {
      progressText.textContent = message;
    }
  }

  private updateFFmpegDownloadProgress(progress: number, message: string) {
    const statusContainer = document.getElementById('ffmpegStatus')!;
    const progressContainer = document.getElementById('ffmpegDownloadProgress')!;
    const progressFill = document.getElementById('ffmpegProgressFill')!;
    const progressText = document.getElementById('ffmpegProgressText')!;
    const readyStatus = document.getElementById('ffmpegReady')!;

    // Show status container
    statusContainer.style.display = 'block';
    
    if (progress < 100) {
      // Show download progress
      progressContainer.style.display = 'block';
      readyStatus.style.display = 'none';
      
      progressFill.style.width = `${progress}%`;
      progressText.textContent = message;
    } else {
      // Hide progress and show ready status
      setTimeout(() => {
        progressContainer.style.display = 'none';
        readyStatus.style.display = 'flex';
      }, 1000);
    }
  }

  private onProcessingComplete(result: any) {
    console.log('Обработка завершена:', result);
    this.updateProgress(100, 'Обработка завершена!');
    
    // Add green gradient to completed progress bar only on success
    const splittingFill = document.getElementById('splittingProgressFill');
    if (splittingFill && result.success) {
      splittingFill.classList.add('completed');
    }
    // Показать раздел результатов и отобразить обработанные сегменты (если элемент существует)
    const legacyResultsSection = document.getElementById('resultsSection');
    if (legacyResultsSection) {
      legacyResultsSection.style.display = 'block';
    }
    this.displayProcessingResults(result);
  }

  private displayProcessingResults(result: any) {
    const resultsDiv = document.getElementById('processingResults');
    if (!resultsDiv) {
      // Современный интерфейс работает через onSplittingComplete
      if (result) {
        this.onSplittingComplete(result);
      }
      return;
    }
    resultsDiv.innerHTML = '';

    if (result.segments && Array.isArray(result.segments)) {
      const segments = result.segments;
      
      // Output folder section
      const summaryDiv = document.createElement('div');
      summaryDiv.className = 'processing-summary';
      
      // Output folder info
      const outputFolder = segments[0]?.path ? this.getParentFolder(segments[0].path) : '';
      console.log('Frontend: First segment path:', segments[0]?.path);
      console.log('Frontend: Calculated outputFolder:', outputFolder);
      if (outputFolder) {
        const folderDiv = document.createElement('div');
        folderDiv.className = 'output-folder';
        folderDiv.innerHTML = `
          <div class="folder-info">
            <svg class="icon" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z"></path>
            </svg>
            <div class="folder-details">
              <div class="folder-label">Папка с сегментами:</div>
              <div class="folder-path" title="${escapeHtml(outputFolder)}">${escapeHtml(this.truncatePath(outputFolder))}</div>
            </div>
          </div>
          <button class="btn btn-primary" id="openFolderBtn">
            <svg class="icon" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M10 6H6a2 2 0 00-2 2v10a2 2 0 002 2h10a2 2 0 002-2v-1M10 6l5 5-5 5"></path>
            </svg>
            Открыть папку
          </button>
        `;
        summaryDiv.appendChild(folderDiv);
        
        // Add event listener for open folder button
        const openFolderBtn = folderDiv.querySelector('#openFolderBtn') as HTMLButtonElement;
        if (openFolderBtn) {
          openFolderBtn.addEventListener('click', () => {
            this.openSegmentsFolder(outputFolder);
          });
        }
      }
      
      // Segments list
      const segmentsDiv = document.createElement('div');
      segmentsDiv.className = 'segments-list';
      
      const segmentsHeader = document.createElement('h4');
      segmentsHeader.textContent = 'Список сегментов:';
      segmentsDiv.appendChild(segmentsHeader);
      
      segments.forEach((segment: any, index: number) => {
        const segmentItem = document.createElement('div');
        segmentItem.className = 'segment-item-compact';
        
        const filename = segment.path ? segment.path.split(/[\\/]/).pop() : `segment_${index + 1}`;
        
        segmentItem.innerHTML = `
          <div class="segment-number">${index + 1}</div>
          <div class="segment-details">
            <div class="segment-name">${escapeHtml(filename)}</div>
            <div class="segment-duration">${escapeHtml(String(segment.duration || 'неизвестно'))}</div>
          </div>
        `;
        
        segmentsDiv.appendChild(segmentItem);
      });

      resultsDiv.appendChild(summaryDiv);
      resultsDiv.appendChild(segmentsDiv);
    } else {
      resultsDiv.innerHTML = '<div class="status status-error">❌ Сегменты не были созданы. Проверьте логи обработки.</div>';
    }
  }


  private getParentFolder(filePath: string): string {
    const lastBackslash = filePath.lastIndexOf('\\');
    const lastForwardSlash = filePath.lastIndexOf('/');
    const lastSlashIndex = Math.max(lastBackslash, lastForwardSlash);

    if (lastSlashIndex === -1) {
      return filePath;
    }

    return filePath.substring(0, lastSlashIndex);
  }

  private truncatePath(path: string, maxLength: number = 50): string {
    if (path.length <= maxLength) return path;
    return '...' + path.slice(-(maxLength - 3));
  }

  private getFileName(path: string): string {
    return path.split(/[\\/]/).pop() || path;
  }

  private createTranscriptionEntry(
    path: string,
    overrides: Partial<TranscriptionFileEntry> = {}
  ): TranscriptionFileEntry {
    return {
      path,
      name: this.getFileName(path),
      ...overrides,
    };
  }

  private updateTranscriptionControls() {
    const hasFiles = this.state.transcriptionFiles.length > 0;
    const mergeBtn = document.getElementById('mergeBtn') as HTMLButtonElement | null;
    const previewBtn = document.getElementById('previewBtn') as HTMLButtonElement | null;

    if (mergeBtn) {
      mergeBtn.disabled = !hasFiles;
    }

    if (previewBtn) {
      previewBtn.disabled = !hasFiles;
    }
  }


  private setDefaultOutputPath() {
    if (this.state.transcriptionFiles.length > 0) {
      const firstEntry = this.state.transcriptionFiles[0];
      if (firstEntry) {
        const directory = this.getParentFolder(firstEntry.path);
        const outputPathInput = document.getElementById('outputPath') as HTMLInputElement | null;
        if (!this.state.lastOutputPath && directory && outputPathInput) {
          outputPathInput.value = directory;
          this.state.lastOutputPath = directory;
        }
      }
    }
  }

  private async selectOutputPath() {
    try {
      const selected = await this.open({
        directory: true,
        multiple: false,
        defaultPath: this.state.lastOutputPath || undefined
      });

      if (selected && typeof selected === 'string') {
        this.state.lastOutputPath = selected;
        const outputPathInput = document.getElementById('outputPath') as HTMLInputElement;
        outputPathInput.value = selected;
      }
    } catch (error) {
      console.error('Ошибка выбора папки:', error);
    }
  }

  private handleTimecodeFormatChange() {
    const timecodeFormat = document.getElementById('mergeTimecodeFormat') as HTMLSelectElement | null;
    const customGroup = document.getElementById('customTimecodeGroup');

    if (!timecodeFormat || !customGroup) {
      return;
    }

    if (timecodeFormat.value === 'custom') {
      customGroup.style.display = 'block';
    } else {
      customGroup.style.display = 'none';
    }
  }

  private displayTranscriptionFiles() {
    const listElement = document.getElementById('transcriptionList');
    if (!listElement) {
      return;
    }

    listElement.innerHTML = '';

    this.state.transcriptionFiles.forEach((entry, index) => {
      const fileItem = document.createElement('div');
      fileItem.className = 'file-item';

      const fileInfo = document.createElement('div');
      fileInfo.className = 'file-item-info';

      const orderDiv = document.createElement('div');
      orderDiv.className = 'file-item-order';
      orderDiv.textContent = (index + 1).toString();

      const fileName = document.createElement('span');
      fileName.className = 'file-item-name';
      fileName.textContent = entry.name;

      const snippet = document.createElement('div');
      snippet.className = 'file-item-snippet';
      if (entry.text) {
        const preview = entry.text.trim();
        snippet.textContent = preview.length > 120 ? `${preview.slice(0, 117)}…` : preview;
      } else {
        snippet.textContent = 'Текст недоступен. Будет загружен при необходимости.';
      }

      fileInfo.appendChild(orderDiv);
      fileInfo.appendChild(fileName);
      fileInfo.appendChild(snippet);

      const actionsDiv = document.createElement('div');
      actionsDiv.className = 'file-item-actions';

      const upButton = document.createElement('button');
      upButton.className = 'icon-btn';
      upButton.onclick = () => this.moveFileUp(index);
      upButton.disabled = index === 0;
      upButton.title = 'Переместить вверх';
      upButton.innerHTML = `
        <svg class="icon" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 15l7-7 7 7"></path>
        </svg>
      `;

      const downButton = document.createElement('button');
      downButton.className = 'icon-btn';
      downButton.onclick = () => this.moveFileDown(index);
      downButton.disabled = index === this.state.transcriptionFiles.length - 1;
      downButton.title = 'Переместить вниз';
      downButton.innerHTML = `
        <svg class="icon" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 9l-7 7-7-7"></path>
        </svg>
      `;

      const deleteButton = document.createElement('button');
      deleteButton.className = 'icon-btn';
      deleteButton.onclick = () => this.removeTranscriptionFile(index);
      deleteButton.title = 'Удалить файл';
      deleteButton.innerHTML = `
        <svg class="icon" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16"></path>
        </svg>
      `;

      actionsDiv.appendChild(upButton);
      actionsDiv.appendChild(downButton);
      actionsDiv.appendChild(deleteButton);

      fileItem.appendChild(fileInfo);
      fileItem.appendChild(actionsDiv);

      listElement.appendChild(fileItem);
    });

    this.updateTranscriptionControls();
  }

  private moveFileUp(index: number) {
    if (index > 0) {
      const file = this.state.transcriptionFiles[index];
      this.state.transcriptionFiles.splice(index, 1);
      this.state.transcriptionFiles.splice(index - 1, 0, file);
      this.displayTranscriptionFiles();
    }
  }

  private moveFileDown(index: number) {
    if (index < this.state.transcriptionFiles.length - 1) {
      const file = this.state.transcriptionFiles[index];
      this.state.transcriptionFiles.splice(index, 1);
      this.state.transcriptionFiles.splice(index + 1, 0, file);
      this.displayTranscriptionFiles();
    }
  }

  public removeTranscriptionFile(index: number) {
    this.state.transcriptionFiles.splice(index, 1);
    this.displayTranscriptionFiles();
  }

  public clearAllTranscriptions() {
    this.state.transcriptionFiles = [];
    this.displayTranscriptionFiles();
  }

  public async openFolder(filePath: string) {
    try {
      // Получить каталог, содержащий файл
      const directory = this.getParentFolder(filePath);
      await this.invoke('open_folder', { path: directory });
    } catch (error) {
      console.error('Ошибка открытия папки:', error);
      // Запасной вариант: копировать путь в буфер обмена
      navigator.clipboard.writeText(filePath);
      alert('Не удалось открыть папку. Путь к файлу скопирован в буфер обмена.');
    }
  }

  public async openSegmentsFolder(folderPath: string) {
    try {
      console.log('Frontend: Открываем папку:', folderPath);
      console.log('Frontend: Длина пути:', folderPath.length);
      console.log('Frontend: Существует ли путь:', folderPath !== null && folderPath !== undefined);
      
      await this.invoke('open_folder', { path: folderPath });
      console.log('Frontend: Команда open_folder выполнена успешно');
    } catch (error) {
      console.error('Ошибка открытия папки с сегментами:', error);
      // Запасной вариант: копировать путь в буфер обмена
      navigator.clipboard.writeText(folderPath);
      alert('Не удалось открыть папку. Путь скопирован в буфер обмена.');
    }
  }

  private async mergeTranscriptions() {
    if (this.state.transcriptionFiles.length === 0) {
      return;
    }

    const mergeBtn = document.getElementById('mergeBtn') as HTMLButtonElement | null;
    const originalText = mergeBtn?.textContent ?? '';

    const selectedEntries = this.getSelectedTranscriptionEntries();
    if (selectedEntries.length === 0) {
      this.showError('Выберите минимум одну транскрипцию для объединения');
      return;
    }

    const outputFormatSelect = document.getElementById('mergeOutputFormat') as HTMLSelectElement | null;
    if (!outputFormatSelect) {
      this.showError('Не удалось определить формат вывода');
      return;
    }

    const outputPathInput = document.getElementById('outputPath') as HTMLInputElement | null;
    const fileNameInput = document.getElementById('outputFileName') as HTMLInputElement | null;
    const timecodeFormatSelect = document.getElementById('mergeTimecodeFormat') as HTMLSelectElement | null;
    const customTimecodeInput = document.getElementById('customTimecodeFormat') as HTMLInputElement | null;
    const includeExtendedInfoCheckbox = document.getElementById('includeExtendedInfo') as HTMLInputElement | null;

    if (!outputPathInput || !fileNameInput || !timecodeFormatSelect || !includeExtendedInfoCheckbox) {
      this.showError('Интерфейс экспорта настроен некорректно');
      return;
    }

    const outputPath = (outputPathInput.value || this.state.lastOutputPath || '').trim();
    if (!outputPath) {
      this.showError('Выберите папку для сохранения результата');
      return;
    }

    const fileName = (fileNameInput.value || 'merged_transcription').trim();
    const outputFormat = outputFormatSelect.value;
    const timecodeFormat = timecodeFormatSelect.value;
    const customTimecodeFormat = timecodeFormat === 'custom'
      ? (customTimecodeInput?.value.trim() || null)
      : null;
    const includeExtendedInfo = includeExtendedInfoCheckbox.checked;

    const filePaths = selectedEntries.map((entry) => entry.path);

    try {
      if (mergeBtn) {
        mergeBtn.disabled = true;
        mergeBtn.textContent = '🔄 Объединяем...';
      }

      await this.invoke('merge_transcriptions', {
        files: filePaths,
        output_format: outputFormat,
      });

      const exportResult = await this.invoke('export_merged_transcription', {
        output_path: outputPath,
        file_name: fileName,
        output_format: outputFormat,
        timecode_format: timecodeFormat,
        custom_timecode_format: customTimecodeFormat,
        include_extended_info: includeExtendedInfo,
      }) as { path?: string; message?: string };

      this.state.lastOutputPath = outputPath;
      if (mergeBtn) {
        mergeBtn.textContent = '✅ Объединено!';
        mergeBtn.disabled = false;
        setTimeout(() => {
          mergeBtn.textContent = originalText;
        }, 2000);
      }

      const exportedPath = exportResult?.path || `${outputPath}/${fileName}`;
      this.showMergeStatus(`✅ Экспорт завершен: ${exportedPath}`, 'success');
      this.updateMergeResults(exportedPath, exportResult?.message);
      this.setStepStatus(4, 'completed');
    } catch (error) {
      console.error('Ошибка объединения транскрипций:', error);
      if (mergeBtn) {
        mergeBtn.textContent = originalText;
        mergeBtn.disabled = false;
      }

      const errorMessage = error instanceof Error ? error.message : 'Произошла неизвестная ошибка';
      this.showMergeStatus(`❌ Ошибка объединения транскрипций: ${errorMessage}`, 'error');
    }
  }

  private showMergeStatus(message: string, type: 'success' | 'error') {
    const statusDiv = document.createElement('div');
    statusDiv.className = `status status-${type}`;
    statusDiv.textContent = message;

    const step4Content = document.getElementById('step4Content');
    const existingStatus = step4Content?.querySelector('.status');
    if (existingStatus) {
      existingStatus.remove();
    }

    step4Content?.appendChild(statusDiv);
    
    setTimeout(() => {
      statusDiv.remove();
    }, 5000);
  }

  private updateMergeResults(filePath: string, message?: string) {
    const resultsSection = document.getElementById('mergeResults');
    const infoContainer = document.getElementById('mergeResultInfo');

    if (!resultsSection || !infoContainer) {
      return;
    }

    resultsSection.style.display = 'block';

    const truncatedPath = this.truncatePath(filePath, 80);
    this.state.lastOutputPath = this.getParentFolder(filePath);

    infoContainer.innerHTML = `
      <div class="result-path">
        <span class="result-label">Файл сохранён:</span>
        <span class="result-value" title="${escapeHtml(filePath)}">${escapeHtml(truncatedPath)}</span>
      </div>
      <div class="result-actions">
        <button class="btn btn-secondary" data-action="open">Открыть папку</button>
        <button class="btn btn-secondary" data-action="copy">Скопировать путь</button>
      </div>
      ${message ? `<div class="result-message">${escapeHtml(message)}</div>` : ''}
    `;

    const openBtn = infoContainer.querySelector('button[data-action="open"]') as HTMLButtonElement | null;
    if (openBtn) {
      openBtn.addEventListener('click', () => {
        this.openFolder(filePath);
      });
    }

    const copyBtn = infoContainer.querySelector('button[data-action="copy"]') as HTMLButtonElement | null;
    if (copyBtn) {
      copyBtn.addEventListener('click', () => {
        navigator.clipboard.writeText(filePath);
        this.showMergeStatus('Путь к файлу скопирован в буфер обмена', 'success');
      });
    }
  }



  private async setupTauriFileDrop() {
    console.log('🔧 Setting up Tauri file drop...');
    
    // Listen for file drop events from Tauri
    await this.listen('tauri://file-drop', (event: any) => {
      console.log('🎯 Tauri file drop event received!', event);
      
      const files = event.payload as string[];
      console.log('📁 Dropped files:', files);
      
      if (files && files.length > 0) {
        // Process each file based on its extension
        const mediaFiles: string[] = [];
        const transcriptionFiles: string[] = [];
        
        files.forEach(filePath => {
          const extension = filePath.split('.').pop()?.toLowerCase();
          console.log('📋 Processing file:', filePath, 'extension:', extension);
          
          // Check if it's a media file
          const mediaExtensions = ['mp4', 'avi', 'mov', 'mkv', 'webm', 'flv', 'wmv', 'mp3', 'wav', 'aac', 'flac', 'ogg', 'm4a', 'wma', 'opus'];
          const transcriptionExtensions = ['txt', 'srt', 'md'];
          
          if (mediaExtensions.includes(extension || '')) {
            mediaFiles.push(filePath);
          } else if (transcriptionExtensions.includes(extension || '')) {
            transcriptionFiles.push(filePath);
          }
        });
        
        // Handle media files
        if (mediaFiles.length > 0) {
          console.log('🎵 Processing media files:', mediaFiles);
          this.handleMediaFiles(mediaFiles).catch((error) => {
            console.error('Ошибка обработки медиафайлов из drag-and-drop:', error);
            this.showFileErrorState('Не удалось обработать файл. Попробуйте еще раз.');
          });
        }
        
        // Handle transcription files  
        if (transcriptionFiles.length > 0) {
          console.log('📝 Processing transcription files:', transcriptionFiles);
          this.handleTranscriptionFiles(transcriptionFiles);
        }
        
        if (mediaFiles.length === 0 && transcriptionFiles.length === 0) {
          this.showFileErrorState('Неподдерживаемый формат файла. Используйте медиа или текстовые файлы.');
        }
      }
    });
    
    console.log('✅ Tauri file drop setup complete');
  }


  private async handleMediaFiles(filePaths: string[]) {
    console.log('🎵 Media file handler called with files:', filePaths.length);
    
    if (filePaths.length > 0) {
      const filePath = filePaths[0]; // Take first file
      console.log('🎵 Processing media file:', filePath);
      
      // Show loading state
      this.showFileLoadingState(true);

      this.state.selectedFile = filePath;
      this.state.lastOutputPath = null;

      const outputPathInput = document.getElementById('outputPath') as HTMLInputElement | null;
      if (outputPathInput) {
        outputPathInput.value = '';
      }

      const defaultDirectory = this.getParentFolder(filePath);
      if (defaultDirectory && outputPathInput) {
        outputPathInput.value = defaultDirectory;
        this.state.lastOutputPath = defaultDirectory;
      }

      const fileNameInput = document.getElementById('outputFileName') as HTMLInputElement | null;
      if (fileNameInput) {
        const originalFileName = this.getFileName(filePath);
        const fileNameWithoutExt = originalFileName.replace(/\.[^.]+$/, '');
        fileNameInput.value = fileNameWithoutExt;
      }

      await this.displayFileInfo(filePath);
      this.setStepStatus(1, 'completed');
      this.enableStep(2);
      (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = false;

      await this.restoreStateIfAvailable(filePath);
    }
  }

  private showFileLoadingState(loading: boolean) {
    const dropZone = document.getElementById('fileDropZone')!;
    const dropIcon = document.getElementById('dropIcon')!;
    const loadingSpinner = document.getElementById('loadingSpinner')!;
    const dropText = document.getElementById('dropText')!;
    const selectBtn = document.getElementById('selectFileBtn')! as HTMLButtonElement;
    
    if (loading) {
      dropZone.classList.add('loading');
      dropIcon.style.display = 'none';
      loadingSpinner.style.display = 'block';
      dropText.textContent = 'Анализ файла...';
      selectBtn.disabled = true;
    } else {
      dropZone.classList.remove('loading');
      dropIcon.style.display = 'block';
      loadingSpinner.style.display = 'none';
      dropText.textContent = 'Перетащите сюда ваш аудио/видео файл';
      selectBtn.disabled = false;
    }
  }

  private showFileSuccessState() {
    const dropZone = document.getElementById('fileDropZone')!;
    const dropText = document.getElementById('dropText')!;
    
    dropZone.classList.remove('loading', 'error');
    dropZone.classList.add('success');
    dropText.textContent = '✓ Файл успешно загружен';
    
    // Remove success state after animation
    setTimeout(() => {
      dropZone.classList.remove('success');
      dropText.textContent = 'Перетащите сюда ваш аудио/видео файл';
    }, 2000);
  }

  private showFileErrorState(message: string) {
    const dropZone = document.getElementById('fileDropZone')!;
    const dropText = document.getElementById('dropText')!;
    
    dropZone.classList.remove('loading', 'success');
    dropZone.classList.add('error');
    dropText.textContent = message;
    
    // Remove error state after animation
    setTimeout(() => {
      dropZone.classList.remove('error');
      dropText.textContent = 'Перетащите сюда ваш аудио/видео файл';
    }, 3000);
  }

  private handleTranscriptionFiles(filePaths: string[]) {
    console.log('📝 Transcription files handler called with files:', filePaths.length);
    
    if (filePaths.length > 0) {
      // Sort files automatically by numeric sequence
      const sorted = this.sortTranscriptionFiles(filePaths);
      this.state.transcriptionFiles = sorted.map((path) => this.createTranscriptionEntry(path));
      this.displayTranscriptionFiles();
      this.setDefaultOutputPath();
      this.enableStep(4);
      this.setStepStatus(4, 'active');
      this.updateTranscriptionControls();
    }
  }

  private sortTranscriptionFiles(filePaths: string[]): string[] {
    return filePaths.sort((a, b) => {
      // Extract filename without path
      const fileA = a.split(/[\\/]/).pop() || '';
      const fileB = b.split(/[\\/]/).pop() || '';
      
      // Try to extract numbers from filenames
      const numberA = this.extractSequenceNumber(fileA);
      const numberB = this.extractSequenceNumber(fileB);
      
      // If both have numbers, sort by number
      if (numberA !== null && numberB !== null) {
        return numberA - numberB;
      }
      
      // If only one has a number, prioritize it
      if (numberA !== null && numberB === null) return -1;
      if (numberA === null && numberB !== null) return 1;
      
      // If neither has numbers, sort alphabetically
      return fileA.localeCompare(fileB, 'ru', { numeric: true });
    });
  }

  private extractSequenceNumber(filename: string): number | null {
    // Remove file extension
    const nameWithoutExt = filename.replace(/\.[^.]*$/, '');
    
    // Pattern 1: Pure numbers at the end (e.g., "1.txt", "part2.srt")
    let match = nameWithoutExt.match(/(\d+)$/);
    if (match) {
      return parseInt(match[1], 10);
    }
    
    // Pattern 2: Numbers with common separators (e.g., "part_1.txt", "часть-2.srt", "segment 3.md")
    match = nameWithoutExt.match(/[_\-\s](\d+)$/);
    if (match) {
      return parseInt(match[1], 10);
    }
    
    // Pattern 3: Numbers after common words (case insensitive)
    match = nameWithoutExt.match(/(?:part|часть|segment|сегмент|file|файл|chapter|глава)[_\-\s]*(\d+)$/i);
    if (match) {
      return parseInt(match[1], 10);
    }
    
    // Pattern 4: First number found in filename (fallback)
    match = nameWithoutExt.match(/(\d+)/);
    if (match) {
      return parseInt(match[1], 10);
    }
    
    return null;
  }

  // ========== МЕТОДЫ ПОШАГОВОГО ПАЙПЛАЙНА ==========

  // Раздел 2: Деление файла
  private async startSplitting() {
    if (!this.state.selectedFile) {
      this.showError('Сначала выберите файл');
      return;
    }

    this.setStepStatus(2, 'active');

    const maxDuration = parseInt((document.getElementById('maxDuration') as HTMLInputElement).value);
    const useSilenceDetection = (document.getElementById('silenceDetection') as HTMLInputElement).checked;

    try {
      // Показать прогресс
      const progressDiv = document.getElementById('splittingProgress')!;
      progressDiv.style.display = 'block';

      // Отключить кнопку
      (document.getElementById('startSplittingBtn') as HTMLButtonElement).disabled = true;

      // Запуск деления файла через Tauri
      const result = await this.invoke('start_audio_processing', {
        filePath: this.state.selectedFile,
        maxDuration: maxDuration * 60, // Конвертировать в секунды
        useSilenceDetection: useSilenceDetection
      }) as ProcessingResult;

      // Обработка результата
      this.onSplittingComplete(result);

    } catch (error) {
      console.error('Ошибка деления файла:', error);
      this.setStepStatus(2, 'error');
      this.showError('Ошибка деления файла: ' + error);
      (document.getElementById('startSplittingBtn') as HTMLButtonElement).disabled = false;
    }
  }

  private onSplittingComplete(result: any) {
    console.log('Деление завершено:', result);

    this.state.audioSegments = result.segments || [];
    this.state.workingDirectory = this.extractWorkingDirectory(result);

    if (!this.state.lastOutputPath && this.state.workingDirectory) {
      const outputPathInput = document.getElementById('outputPath') as HTMLInputElement | null;
      if (outputPathInput) {
        outputPathInput.value = this.state.workingDirectory;
      }
      this.state.lastOutputPath = this.state.workingDirectory;
    }

    // Скрыть прогресс
    const progressDiv = document.getElementById('splittingProgress')!;
    progressDiv.style.display = 'none';

    // Показать результаты
    const resultsDiv = document.getElementById('splittingResults')!;
    resultsDiv.style.display = 'block';

    const segmentsList = document.getElementById('segmentsList')!;
    this.populateSegmentsList(segmentsList);

    // Завершить шаг 2 и включить шаг 3
    this.setStepStatus(2, 'completed');
    this.enableStep(3);

    // Включить кнопку деления
    (document.getElementById('startSplittingBtn') as HTMLButtonElement).disabled = false;
  }

  private populateSegmentsList(container: HTMLElement) {
    container.innerHTML = '';

    this.state.audioSegments.forEach((segment, index) => {
      const segmentDiv = document.createElement('div');
      segmentDiv.className = 'segment-item';

      const filename = segment.path ? (segment.path.split(/[\\/]/).pop() || `segment_${index + 1}`) : `segment_${index + 1}`;
      const duration = segment.duration || 'неизвестно';

      segmentDiv.innerHTML = `
        <div class="segment-info">
          <div class="segment-number">${index + 1}</div>
          <div class="segment-details">
            <div class="segment-name">${escapeHtml(filename)}</div>
            <div class="segment-duration">${escapeHtml(duration)}</div>
          </div>
        </div>
        <input type="checkbox" class="segment-checkbox" data-index="${index}" checked>
      `;

      container.appendChild(segmentDiv);
    });
  }

  private extractWorkingDirectory(result: any): string | null {
    if (result.segments && result.segments.length > 0) {
      const firstSegmentPath = result.segments[0].path;
      if (firstSegmentPath) {
        const lastSlashIndex = Math.max(
          firstSegmentPath.lastIndexOf('\\'),
          firstSegmentPath.lastIndexOf('/')
        );
        if (lastSlashIndex !== -1) {
          return firstSegmentPath.substring(0, lastSlashIndex);
        }
      }
    }
    return null;
  }

  // Раздел 3: Транскрибирование
  private async saveApiKey() {
    const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
    const apiKey = apiKeyInput.value.trim();

    if (!apiKey) {
      this.showApiKeyStatus('Введите API ключ', 'error');
      return;
    }

    try {
      await this.invoke('save_api_key', { apiKey });
      this.showApiKeyStatus('API ключ сохранен', 'success');
      this.hasStoredApiKey = true;
      this.checkTranscriptionReadiness();
    } catch (error) {
      console.error('Ошибка сохранения API ключа:', error);
      this.showApiKeyStatus('Ошибка сохранения API ключа', 'error');
    }
  }

  private async removeApiKey() {
    try {
      await this.invoke('remove_api_key');
      const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
      apiKeyInput.value = '';
      this.showApiKeyStatus('API ключ удалён', 'success');
      this.hasStoredApiKey = false;
      this.checkTranscriptionReadiness();
    } catch (error) {
      this.showApiKeyStatus(`Ошибка удаления: ${error}`, 'error');
    }
  }

  private showApiKeyStatus(message: string, type: 'success' | 'error' | 'info') {
    const statusDiv = document.getElementById('apiKeyStatus')!;
    statusDiv.className = `status status-${type}`;
    statusDiv.textContent = message;
    statusDiv.style.display = 'block';

    setTimeout(() => {
      statusDiv.style.display = 'none';
    }, 3000);
  }

  private checkTranscriptionReadiness() {
    const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
    const hasApiKey = apiKeyInput.value.trim().length > 0 || this.hasStoredApiKey;
    const hasSegments = this.state.audioSegments.length > 0;

    (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = !(hasApiKey && hasSegments);
    (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = !(hasApiKey && hasSegments);
  }

  private async transcribeAllSegments() {
    if (this.state.audioSegments.length === 0) {
      this.showError('Нет сегментов для транскрибирования');
      return;
    }

    this.setStepStatus(3, 'active');

    const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
    const languageSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const includeTimestamps = (document.getElementById('includeTimestamps') as HTMLInputElement).checked;
    const speakerDiarization = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;

    try {
      // Показать прогресс
      const progressDiv = document.getElementById('transcribeProgress')!;
      progressDiv.style.display = 'block';

      // Отключить кнопки
      (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = true;
      (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = true;

      // Запуск транскрибирования
      const result = await this.invoke('transcribe_segments', {
        request: {
          segments: this.state.audioSegments,
          model: modelSelect.value,
          language: languageSelect.value,
          include_timestamps: includeTimestamps,
          speaker_diarization: speakerDiarization,
        },
      }) as TranscribeSegmentsResponse;

      this.onTranscriptionComplete(result);

    } catch (error) {
      console.error('Ошибка транскрибирования:', error);
      this.setStepStatus(3, 'error');
      this.showError('Ошибка транскрибирования: ' + error);
      (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = false;
      (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = false;
    }
  }

  private async transcribeSelectedSegments() {
    const checkboxes = document.querySelectorAll('.segment-checkbox:checked') as NodeListOf<HTMLInputElement>;
    const selectedIndices = Array.from(checkboxes).map(cb => parseInt(cb.dataset.index!));
    const selectedSegments = selectedIndices.map(i => this.state.audioSegments[i]);

    if (selectedSegments.length === 0) {
      this.showError('Выберите сегменты для транскрибирования');
      return;
    }

    this.setStepStatus(3, 'active');

    const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
    const languageSelect = document.getElementById('transcribeLanguageSelect') as HTMLSelectElement;
    const includeTimestamps = (document.getElementById('includeTimestamps') as HTMLInputElement).checked;
    const speakerDiarization = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;

    try {
      // Показать прогресс
      const progressDiv = document.getElementById('transcribeProgress')!;
      progressDiv.style.display = 'block';

      // Отключить кнопки
      (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = true;
      (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = true;

      // Запуск транскрибирования выбранных сегментов
      const result = await this.invoke('transcribe_segments', {
        request: {
          segments: selectedSegments,
          model: modelSelect.value,
          language: languageSelect.value,
          include_timestamps: includeTimestamps,
          speaker_diarization: speakerDiarization,
        },
      }) as TranscribeSegmentsResponse;

      this.onTranscriptionComplete(result);

    } catch (error) {
      console.error('Ошибка транскрибирования:', error);
      this.setStepStatus(3, 'error');
      this.showError('Ошибка транскрибирования: ' + error);
      (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = false;
      (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = false;
    }
  }

  private onTranscriptionComplete(result: TranscribeSegmentsResponse) {
    console.log('Транскрибирование завершено:', result);

    const entries = (result.transcriptions || []).map((item) =>
      this.createTranscriptionEntry(item.path, {
        text: item.text,
        startTime: item.start_time,
        segmentIndex: item.segment_index,
        confidence: item.confidence,
      })
    );

    this.state.transcriptionFiles = entries;

    // Скрыть прогресс
    const progressDiv = document.getElementById('transcribeProgress')!;
    progressDiv.style.display = 'none';

    // Завершить шаг 3 и включить шаг 4
    if (result.success) {
      this.setStepStatus(3, 'completed');
      this.enableStep(4);
    } else {
      this.setStepStatus(3, 'error');
      const failedCount = result.failed_segments?.length || 0;
      const totalCount = result.total_segments || 0;
      if (failedCount === totalCount) {
        this.showError(
          `Транскрибирование не удалось: все ${totalCount} сегментов не удалось обработать`
        );
      } else {
        this.showError(
          `Транскрибирование частично завершено: ${failedCount} из ${totalCount} сегментов не удалось обработать`
        );
        this.enableStep(4);
      }
    }

    // Always reset step 4 merge state when new transcription results arrive,
    // so stale merge output from a previous run is never shown alongside new transcriptions.
    this.setStepStatus(4, 'pending');
    const mergeResults = document.getElementById('mergeResults');
    const mergeResultInfo = document.getElementById('mergeResultInfo');
    if (mergeResults) mergeResults.style.display = 'none';
    if (mergeResultInfo) mergeResultInfo.textContent = '';
    // Also remove any transient merge status banner that showMergeStatus() may have created
    const step4Content = document.getElementById('step4Content');
    const staleStatus = step4Content?.querySelector('.status');
    if (staleStatus) staleStatus.remove();

    // Update results UI - show if transcriptions exist, hide if all failed
    const resultsDiv = document.getElementById('transcribeResults')!;
    const transcriptionList = document.getElementById('transcriptionList')!;
    if (result.transcriptions.length > 0) {
      resultsDiv.style.display = 'block';
      this.populateTranscriptionList(transcriptionList);
    } else {
      resultsDiv.style.display = 'none';
      transcriptionList.textContent = '';
      // Also clear the step 4 available-transcriptions grid to avoid stale checkboxes
      const availableTranscriptions = document.getElementById('availableTranscriptions');
      const availableList = document.getElementById('availableTranscriptionsList');
      if (availableTranscriptions) availableTranscriptions.style.display = 'none';
      if (availableList) availableList.textContent = '';
    }
    this.updateTranscriptionControls();
    this.setDefaultOutputPath();

    // Включить кнопки обратно
    (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = false;
    (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = false;
  }

  private populateTranscriptionList(container: HTMLElement) {
    container.innerHTML = '';

    const summaryDiv = document.createElement('div');
    summaryDiv.className = 'transcription-summary';
    summaryDiv.innerHTML = `
      <p style="color: var(--text-primary); font-size: 16px;">
        Создано транскрипций: <strong>${this.state.transcriptionFiles.length}</strong>
      </p>
    `;
    container.appendChild(summaryDiv);

    const availableTranscriptions = document.getElementById('availableTranscriptions');
    const availableList = document.getElementById('availableTranscriptionsList');
    if (availableTranscriptions && availableList) {
      availableTranscriptions.style.display = this.state.transcriptionFiles.length > 0 ? 'block' : 'none';
      this.populateAvailableTranscriptions(availableList);
    }
  }

  private populateAvailableTranscriptions(container: HTMLElement) {
    container.innerHTML = '';

    this.state.transcriptionFiles.forEach((entry, index) => {
      const fileDiv = document.createElement('div');
      fileDiv.className = 'available-transcription-item';

      const status = entry.text ? 'Готово к объединению' : 'Будет объединено как есть';

      fileDiv.innerHTML = `
        <input type="checkbox" class="transcription-checkbox" data-index="${index}" checked>
        <div class="transcription-info">
          <div class="transcription-name">${escapeHtml(entry.name)}</div>
          <div class="transcription-status">${status}</div>
        </div>
      `;

      container.appendChild(fileDiv);
    });
  }

  // Раздел 4: Объединение и экспорт
  private async previewMergedTranscription() {
    const selectedEntries = this.getSelectedTranscriptionEntries();
    if (selectedEntries.length === 0) {
      this.showError('Выберите транскрипции для предпросмотра');
      return;
    }

    try {
      const transcriptionPayload = await Promise.all(
        selectedEntries.map(async (entry): Promise<TranscriptionResult> => {
          let text = entry.text;

          if (!text) {
            // Read via backend command — not restricted by Tauri fs-scope
            text = await this.invoke<string>('read_text_file', { path: entry.path });
            entry.text = text;
          }

          return {
            path: entry.path,
            text,
            segment_index: entry.segmentIndex ?? 0,
            start_time: entry.startTime ?? 0,
            confidence: entry.confidence ?? 1,
          };
        })
      );

      const result = await this.invoke('preview_merged_transcription', {
        transcription_files: transcriptionPayload,
        output_format: (document.getElementById('mergeOutputFormat') as HTMLSelectElement).value,
        timecode_format: (document.getElementById('mergeTimecodeFormat') as HTMLSelectElement).value,
        include_extended_info: (document.getElementById('includeExtendedInfo') as HTMLInputElement).checked,
      }) as { preview: string };

      // Показать предпросмотр в модальном окне или отдельном разделе
      this.showPreviewModal(result.preview);

    } catch (error) {
      console.error('Ошибка предпросмотра:', error);
      this.showError('Ошибка предпросмотра: ' + error);
    }
  }

  private showPreviewModal(previewText: string) {
    // Создать простое модальное окно для предпросмотра
    const modal = document.createElement('div');
    modal.className = 'preview-modal';
    modal.innerHTML = `
      <div class="modal-content">
        <div class="modal-header">
          <h3>Предпросмотр объединенной транскрипции</h3>
          <button class="modal-close">&times;</button>
        </div>
        <div class="modal-body">
          <pre class="preview-content"></pre>
        </div>
        <div class="modal-footer">
          <button class="btn btn-secondary modal-close-btn">Закрыть</button>
        </div>
      </div>
    `;

    const preElement = modal.querySelector('.preview-content') as HTMLPreElement;
    preElement.textContent = previewText;

    document.body.appendChild(modal);

    // Обработчик закрытия
    modal.querySelector('.modal-close')!.addEventListener('click', () => {
      modal.remove();
    });

    const closeBtn = modal.querySelector('.modal-close-btn') as HTMLButtonElement;
    closeBtn.addEventListener('click', () => modal.remove());
  }

  private getSelectedTranscriptionEntries(): TranscriptionFileEntry[] {
    const checkboxes = document.querySelectorAll('.transcription-checkbox:checked') as NodeListOf<HTMLInputElement>;
    return Array.from(checkboxes)
      .map((cb) => {
        const index = parseInt(cb.dataset.index || '', 10);
        return Number.isNaN(index) ? undefined : this.state.transcriptionFiles[index];
      })
      .filter((entry): entry is TranscriptionFileEntry => Boolean(entry));
  }

  // Полный пайплайн
  private async runFullPipeline() {
    if (!this.state.selectedFile) {
      this.showError('Сначала выберите файл');
      return;
    }

    // Проверить API ключ
    const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
    if (!apiKeyInput.value.trim() && !this.hasStoredApiKey) {
      this.showError('Введите и сохраните API ключ для транскрибирования');
      return;
    }

    try {
      // Отключить главную кнопку
      (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = true;

      // Установить все шаги как активные
      this.setStepStatus(1, 'completed');
      this.setStepStatus(2, 'active');

      // Параметры из всех разделов
      const maxDuration = parseInt((document.getElementById('maxDuration') as HTMLInputElement).value);
      const useSilenceDetection = (document.getElementById('silenceDetection') as HTMLInputElement).checked;
      const model = (document.getElementById('transcribeModelSelect') as HTMLSelectElement).value;
      const language = (document.getElementById('transcribeLanguageSelect') as HTMLSelectElement).value;
      const includeTimestamps = (document.getElementById('includeTimestamps') as HTMLInputElement).checked;
      const speakerDiarization = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;
      const outputFormat = (document.getElementById('mergeOutputFormat') as HTMLSelectElement).value;
      const timecodeFormat = (document.getElementById('mergeTimecodeFormat') as HTMLSelectElement).value;
      const includeExtendedInfo = (document.getElementById('includeExtendedInfo') as HTMLInputElement).checked;
      const outputPathInput = document.getElementById('outputPath') as HTMLInputElement | null;
      const fileNameInput = document.getElementById('outputFileName') as HTMLInputElement | null;

      if (!outputPathInput || !fileNameInput) {
        this.showError('Интерфейс экспорта настроен некорректно');
        return;
      }

      let outputPath = outputPathInput.value.trim();
      if (!outputPath) {
        outputPath = this.state.lastOutputPath || (this.state.selectedFile ? this.getParentFolder(this.state.selectedFile) : '');
        if (!outputPath) {
          this.showError('Выберите папку для сохранения результата');
          (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = false;
          return;
        }
        outputPathInput.value = outputPath;
        this.state.lastOutputPath = outputPath;
      }

      const fileName = fileNameInput.value.trim() || 'merged_transcription';

      // Запустить полный пайплайн через существующий PipelineControl или новую команду
      const result = await this.invoke('run_full_transcription_pipeline', {
        request: {
          file_path: this.state.selectedFile,
          max_duration: maxDuration * 60,
          use_silence_detection: useSilenceDetection,
          model,
          language,
          include_timestamps: includeTimestamps,
          speaker_diarization: speakerDiarization,
          output_format: outputFormat,
          timecode_format: timecodeFormat,
          include_extended_info: includeExtendedInfo,
          output_path: outputPath,
          file_name: fileName,
        },
      }) as FullPipelineResponse;

      // Обработать результат полного пайплайна
      this.onFullPipelineComplete(result);

    } catch (error) {
      console.error('Ошибка полного пайплайна:', error);
      this.showError('Ошибка полного пайплайна: ' + error);
      (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = false;
    }
  }

  private onFullPipelineComplete(result: FullPipelineResponse) {
    console.log('Полный пайплайн завершен:', result);

    // Обновить состояние
    this.state.audioSegments = result.segments || [];
    this.state.transcriptionFiles = (result.transcriptions || []).map((item) =>
      this.createTranscriptionEntry(item.path, {
        text: item.text,
        startTime: item.start_time,
        segmentIndex: item.segment_index,
        confidence: item.confidence,
      })
    );
    this.state.workingDirectory = this.extractWorkingDirectory(result);

    // Завершить все шаги
    this.setStepStatus(2, 'completed');
    this.setStepStatus(3, 'completed');
    this.setStepStatus(4, 'completed');

    // Обновить интерфейс
    this.populateSegmentsList(document.getElementById('segmentsList')!);
    this.populateTranscriptionList(document.getElementById('transcriptionList')!);

    // Показать все результаты
    document.getElementById('splittingResults')!.style.display = 'block';
    document.getElementById('transcribeResults')!.style.display = 'block';
    document.getElementById('mergeResults')!.style.display = 'block';

    // Включить главную кнопку обратно
    (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = false;
    this.updateTranscriptionControls();
  }

  // Вспомогательные методы для пошагового интерфейса
  private setStepStatus(stepNumber: number, status: 'pending' | 'active' | 'completed' | 'error') {
    this.state.stepStatuses[stepNumber] = status;

    const stepElement = document.querySelector(`[data-step="${stepNumber}"]`)!;
    console.log(`Setting step ${stepNumber} to ${status}`);

    stepElement.classList.remove('step-pending', 'step-active', 'step-completed', 'step-error');
    stepElement.classList.add(`step-${status}`);
    console.log(`Step ${stepNumber} classes:`, stepElement.className);

    this.updateStepIcon(stepNumber, status);
  }

  private updateStepIcon(stepNumber: number, status: string) {
    const statusContainer = document.getElementById(`step${stepNumber}Status`);
    if (!statusContainer) {
      console.warn(`Контейнер статуса для шага ${stepNumber} не найден`);
      return;
    }

    const statusIndicator = statusContainer.querySelector<HTMLElement>('.status-indicator');
    if (statusIndicator) {
      statusIndicator.classList.remove(
        'status-pending',
        'status-active',
        'status-completed',
        'status-error',
        'status-loading',
      );

      switch (status) {
        case 'pending':
          statusIndicator.classList.add('status-pending');
          break;
        case 'active':
          statusIndicator.classList.add('status-active', 'status-loading');
          break;
        case 'completed':
          statusIndicator.classList.add('status-completed');
          break;
        case 'error':
          statusIndicator.classList.add('status-error');
          break;
      }

      statusIndicator.setAttribute('data-status', status);
    }

    const statusIcon = statusContainer.querySelector<SVGSVGElement>('svg.icon');
    if (!statusIcon) {
      // В новом дизайне индикатор состоит из "лепестков" и не использует SVG иконку.
      return;
    }

    statusIcon.classList.remove('icon-pending', 'icon-active', 'icon-completed', 'icon-error');
    let iconPath = '';
    switch (status) {
      case 'pending':
        iconPath = '<circle cx="12" cy="12" r="10"></circle><path d="M12 6v6l4 2"></path>';
        statusIcon.style.animation = 'none';
        break;
      case 'active':
        iconPath = '<circle cx="12" cy="12" r="10"></circle><path d="M12 2v4m6.364.636l-2.828 2.828M22 12h-4m-1.636 6.364l-2.828-2.828M12 22v-4m-6.364-1.636l2.828-2.828M2 12h4m1.636-6.364l2.828 2.828"></path>';
        statusIcon.style.animation = 'spin 1s linear infinite';
        break;
      case 'completed':
        statusIcon.style.animation = 'none';
        iconPath = '<path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 12l2 2 4-4m6 2a9 9 0 11-18 0 9 9 0 0118 0z"></path>';
        break;
      case 'error':
        statusIcon.style.animation = 'none';
        iconPath = '<circle cx="12" cy="12" r="10"></circle><line x1="15" y1="9" x2="9" y2="15"></line><line x1="9" y1="9" x2="15" y2="15"></line>';
        break;
    }

    statusIcon.classList.add(`icon-${status}`);
    statusIcon.innerHTML = iconPath;
  }

  private enableStep(stepNumber: number) {
    const stepElement = document.querySelector(`[data-step="${stepNumber}"]`)!;
    stepElement.classList.remove('step-disabled');

    // Включить соответствующие кнопки
    if (stepNumber === 2) {
      (document.getElementById('startSplittingBtn') as HTMLButtonElement).disabled = false;
    } else if (stepNumber === 3) {
      this.checkTranscriptionReadiness();
    } else if (stepNumber === 4) {
      this.updateTranscriptionControls();
    }
  }

  private showError(message: string) {
    // Показать уведомление об ошибке
    alert(`Ошибка: ${message}`);
    console.error('Pipeline Error:', message);
  }

  private clearState() {
    this.state = {
      selectedFile: null,
      transcriptionFiles: [],
      isProcessing: false,
      currentStage: null,
      progress: 0,
      lastOutputPath: null,
      audioSegments: [],
      workingDirectory: null,
      currentStep: 1,
      stepStatuses: {
        1: 'pending',
        2: 'pending',
        3: 'pending',
        4: 'pending'
      }
    };

    this.initializeSteps();

    const fileInfo = document.getElementById('fileInfo')!;
    fileInfo.style.display = 'none';

    const ffmpegStatus = document.getElementById('ffmpegStatus')!;
    ffmpegStatus.style.display = 'none';

    const splittingResults = document.getElementById('splittingResults')!;
    splittingResults.style.display = 'none';

    const transcribeResults = document.getElementById('transcribeResults')!;
    transcribeResults.style.display = 'none';

    const mergeResults = document.getElementById('mergeResults')!;
    mergeResults.style.display = 'none';

    const availableTranscriptions = document.getElementById('availableTranscriptions')!;
    if (availableTranscriptions) {
      availableTranscriptions.style.display = 'none';
    }

    const outputPathInput = document.getElementById('outputPath') as HTMLInputElement;
    outputPathInput.value = '';

    const fileNameInput = document.getElementById('outputFileName') as HTMLInputElement;
    fileNameInput.value = 'merged_transcription';

    (document.getElementById('runFullPipelineBtn') as HTMLButtonElement).disabled = true;
    (document.getElementById('startSplittingBtn') as HTMLButtonElement).disabled = true;
    (document.getElementById('transcribeAllBtn') as HTMLButtonElement).disabled = true;
    (document.getElementById('transcribeSelectedBtn') as HTMLButtonElement).disabled = true;
    (document.getElementById('mergeBtn') as HTMLButtonElement).disabled = true;
    (document.getElementById('previewBtn') as HTMLButtonElement).disabled = true;

    const dropText = document.getElementById('dropText')!;
    dropText.textContent = 'Перетащите сюда ваш аудио/видео файл';
  }

}
