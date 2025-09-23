export interface ModelOption {
  id: string;
  label: string;
  description: string;
}

export class ModelSelector {
  private readonly select: HTMLSelectElement;
  private readonly options: ModelOption[] = [
    {
      id: 'gemini-2.0-flash-8b',
      label: 'Gemini 2.0 Flash 8B (бесплатно)',
      description: 'Быстрая модель с оптимальным качеством для большинства задач',
    },
    {
      id: 'gemini-2.0-flash',
      label: 'Gemini 2.0 Flash',
      description: 'Платная модель с повышенной точностью и контекстом',
    },
    {
      id: 'gemini-1.5-pro',
      label: 'Gemini 1.5 Pro',
      description: 'Премиальная модель с максимальной точностью и контекстом',
    },
  ];

  constructor(selectId: string) {
    const element = document.getElementById(selectId);
    if (!element) {
      throw new Error(`Не удалось найти элемент выбора модели: ${selectId}`);
    }

    this.select = element as HTMLSelectElement;
    this.populate();
  }

  private populate() {
    this.select.innerHTML = '';

    this.options.forEach((option) => {
      const node = document.createElement('option');
      node.value = option.id;
      node.textContent = option.label;
      node.title = option.description;
      this.select.appendChild(node);
    });

    this.select.value = this.options[0]?.id ?? '';
  }

  public getSelectedModel(): string {
    return this.select.value;
  }

  public setSelectedModel(modelId: string) {
    if (this.options.some((option) => option.id === modelId)) {
      this.select.value = modelId;
    }
  }
}
