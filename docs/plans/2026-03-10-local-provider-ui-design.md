# Дизайн UI/UX: Local Server Provider

Дата: 2026-03-10

## Контекст

Интеграция `stenograf-locald` как второго провайдера транскрипции. Технический контракт описан в `2026-03-10-phase12-integration-spec.md`. Этот документ фиксирует UI/UX решения.

## Общая структура экрана

Вертикальный поток карточек (без изменений в layout):

1. **Карточка "Файл"** — без изменений
2. **Карточка "Настройки"** — segmented control провайдера наверху, содержимое меняется
3. **Launch Block** — только кнопка "Запустить конвейер"
4. **Execution Area** — стадии адаптируются под провайдера
5. **Sticky Footer** — dots адаптируются под провайдера

## Переключатель провайдера

- **Тип:** segmented control (два сегмента в строку)
- **Расположение:** в начале карточки "Настройки", перед остальным содержимым
- **Варианты:** `Gemini Cloud` | `Local Server`
- **Сохранение:** выбор персистится в `PersistService`

## Карточка "Настройки" — Gemini Cloud

Когда таб `Gemini Cloud` активен — текущий UI без изменений:

- Аккордеон "Деление файла" (макс. длительность, умное разделение)
- Аккордеон "Расшифровка" (модель, язык, таймкоды, диаризация + режим, температура)
- Аккордеон "Экспорт" (формат, таймкоды, расширенная инфо, путь, имя файла)
- Поле API-ключа Gemini + кнопки "Сохранить" / "Удалить"

## Карточка "Настройки" — Local Server

Когда таб `Local Server` активен — один плоский блок (без аккордеонов):

### Подключение

- **URL сервера** — текстовое поле, placeholder `http://127.0.0.1:3470`
- **API-ключ** — password input, placeholder `sl_...`
- **Кнопки "Сохранить" / "Удалить"** — для API-ключа
- **Кнопка "Проверить"** — запускает test connection (`GET /healthz` + `GET /v1/auth/me`). Disabled пока ключ не сохранён.
- **Статус подключения** — persistent inline-блок. Не исчезает автоматически. Сбрасывается только при изменении URL, ключа или новом тесте. Примеры:
  - Успех: "Подключено: stenograf-locald v0.1.0"
  - Ошибка сервера: "Сервер недоступен"
  - Ошибка auth: "Неверный API-ключ (401)"

### Источник истины для API-ключа

Запуск pipeline и Test Connection работают **только с сохранённым ключом** из secure storage. Текст в поле ввода — это промежуточное значение для кнопки "Сохранить", он не используется напрямую для auth-запросов.

Кнопка "Проверить" и кнопка "Запустить" disabled, пока ключ не сохранён в keyring. После сохранения отображается индикатор "Ключ сохранён".

Это же правило применяется к Gemini-ключу (исправление текущего поведения, где несохранённый текст в поле активировал кнопку запуска).

### Настройки расшифровки

- **Диаризация** — чекбокс "Определять спикеров" (маппится в `diarization=true/false`)

### Экспорт

- **Формат вывода** — только TXT (SRT и Markdown недоступны)
- **Путь для сохранения** — как сейчас
- **Имя файла** — как сейчас

### Что не показывается

Следующие настройки скрываются (не disabled, а отсутствуют):

- Модель (сервер использует свою)
- Язык
- Таймкоды
- Режим диаризации (universal/court)
- Температура
- Context window
- Деление файла (макс. длительность, умное разделение)
- Формат таймкодов
- Расширенная информация

## Launch Block

Содержит только кнопку "Запустить конвейер".

API-ключ и URL переехали в карточку "Настройки".

Кнопка disabled если:

- **Gemini:** нет файла или нет сохранённого API-ключа в keyring
- **Local Server:** нет файла, или нет URL сервера, или нет сохранённого API-ключа в keyring

## Execution Area

### Gemini Cloud — без изменений

Три стадии: Деление → Расшифровка → Экспорт

С посегментным списком, usage summary.

### Local Server

Три стадии с отдельными stage IDs (не relabel существующих):

1. **Отправка файла** — stage ID: `uploading`. Прогресс загрузки multipart на сервер.
2. **Расшифровка** — stage ID: `transcribing`. Polling `GET /v1/jobs/{id}`, прогресс `0..100%`.
3. **Сохранение** — stage ID: `saving`. Запись результата в файл.

Без посегментного списка. Без usage summary.

### Event model

Текущий фронтенд использует `PipelineStage = 'splitting' | 'transcription' | 'merging'`. Для Local Server вводятся provider-specific stage IDs:

```
type GeminiStage = 'splitting' | 'transcription' | 'merging'
type LocalStage = 'uploading' | 'transcribing' | 'saving'
type PipelineStage = GeminiStage | LocalStage
```

Маршрутизация событий, exec-cards и footer dots определяют набор стадий на основе текущего провайдера. Gemini и Local Server не переиспользуют stage IDs друг друга.

## Sticky Footer

### Gemini Cloud — без изменений

Три dots: `Деление` → `Расшифровка` → `Экспорт`

### Local Server

Три dots: `Отправка` → `Расшифровка` → `Сохранение`

Footer dots рендерятся динамически на основе provider-specific stage list.

## Модель состояния (PersistService)

### Provider-scoped settings

Настройки Gemini и Local Server хранятся раздельно и не пересекаются. Переключение провайдера не трогает настройки другого.

```
PipelineSettings {
  provider: 'gemini_cloud' | 'local_server'    // NEW

  // Gemini-scoped (используются только при provider=gemini_cloud)
  model, language, includeTimestamps, speakerDiarization,
  diarizationMode, temperature, contextWindow,
  maxChunkDuration, useSilenceDetection,
  outputFormat, timecodeFormat, includeExtendedInfo,
  useCache, autoCleanup, saveIntermediate

  // Local-scoped (используются только при provider=local_server)
  localServerUrl: string                        // NEW
  localSpeakerDiarization: boolean              // NEW

  // Shared (используются обоими провайдерами)
  outputPath, outputFileName
}
```

Для Local Server `outputFormat` всегда `txt` — это constraint провайдера, а не настройка пользователя. При `run` с `local_server` фронтенд передаёт `txt` вне зависимости от сохранённого `outputFormat`.

### Secure storage

API-ключи хранятся в keyring, не в localStorage:

- `gemini_api_key` — ключ Gemini
- `local_server_api_key` — ключ Local Server

Ключи полностью разделены. Переключение провайдера не влияет на хранение ключей.

## Ошибки в UI

Каждая ошибка должна быть различима:

| Ошибка | Где показывается |
|--------|-----------------|
| URL пустой | Валидация при запуске, inline |
| Нет API-ключа | Валидация при запуске, inline |
| Сервер недоступен | Результат Test Connection |
| `/healthz` не stenograf-locald | Результат Test Connection |
| Ключ невалиден (401) | Результат Test Connection |
| Нет доступа (403) | Результат Test Connection |
| Job failed | Execution area, стадия "Расшифровка" |
| Job cancelled | Execution area, стадия "Расшифровка" |
| Неожиданный формат ответа | Execution area, текущая стадия |

## Перспектива

Упрощённый блок Local Server спроектирован с возможностью расширения:

- Выбор модели (когда API сервера это поддержит)
- Дополнительные параметры расшифровки
- WebSocket для real-time прогресса вместо polling
