export interface ApiKeyStatus {
  stored: boolean;
  valid: boolean;
}

type InvokeFn = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export class ApiKeyManager {
  private readonly input: HTMLInputElement;
  private readonly status: HTMLElement;
  private readonly saveButton: HTMLButtonElement;
  private readonly removeButton: HTMLButtonElement;
  private readonly invoke: InvokeFn;

  constructor(invoke: InvokeFn) {
    const input = document.getElementById('pipelineApiKeyInput');
    const status = document.getElementById('pipelineApiKeyStatus');
    const saveBtn = document.getElementById('pipelineSaveKeyBtn');
    const removeBtn = document.getElementById('pipelineRemoveKeyBtn');

    if (!input || !status || !saveBtn || !removeBtn) {
      throw new Error('Не удалось инициализировать менеджер API ключа');
    }

    this.input = input as HTMLInputElement;
    this.status = status;
    this.saveButton = saveBtn as HTMLButtonElement;
    this.removeButton = removeBtn as HTMLButtonElement;
    this.invoke = invoke;
  }

  public async initialize() {
    await this.refreshStatus();
    this.bindEvents();
  }

  private bindEvents() {
    this.saveButton.addEventListener('click', async () => {
      const value = this.input.value.trim();
      if (!value) {
        this.showStatus('Введите ключ перед сохранением', 'warning');
        return;
      }

      try {
        await this.invoke('save_api_key', { apiKey: value });
        this.showStatus('API ключ сохранён', 'success');
      } catch (error: any) {
        this.showStatus(`Ошибка сохранения: ${error}`, 'error');
      } finally {
        await this.refreshStatus();
      }
    });

    this.removeButton.addEventListener('click', async () => {
      try {
        await this.invoke('remove_api_key');
        this.input.value = '';
        this.showStatus('API ключ удалён', 'warning');
      } catch (error: any) {
        this.showStatus(`Ошибка удаления: ${error}`, 'error');
      } finally {
        await this.refreshStatus();
      }
    });
  }

  private async refreshStatus() {
    try {
      const status = await this.invoke<ApiKeyStatus>('get_api_key_status');
      if (!status.stored) {
        this.showStatus('Ключ не сохранён', 'warning');
      } else if (!status.valid) {
        this.showStatus('Ключ сохранён, но не прошёл проверку', 'error');
      } else {
        this.showStatus('Ключ сохранён и готов к использованию', 'success');
      }
    } catch (error) {
      this.showStatus(`Не удалось проверить ключ: ${error}`, 'error');
    }
  }

  private showStatus(message: string, variant: 'success' | 'warning' | 'error') {
    this.status.textContent = message;
    this.status.style.display = 'block';
    this.status.className = `status status-${variant}`;
  }
}
