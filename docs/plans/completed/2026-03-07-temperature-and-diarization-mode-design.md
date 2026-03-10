# Дизайн: Настройка температуры + Режим диаризации

Дата: 2026-03-07

## Фича 1: Настройка температуры

### Проблема

Температура уже есть в `PersistService.ts` (default 0.0) и в `TranscriptionOptions` в Rust, но в `commands.rs:838` она захардкожена как `0.0` и не пробрасывается из фронтенда. В UI нет контрола.

### Решение

Слайдер + числовое поле ввода в секции «Расшифровка», рядом с выбором модели и языка.

### Поведение UI

- Диапазон: 0.0-2.0, шаг 0.1
- Clamp значений за пределами диапазона
- Округление до 1 знака после запятой
- Десятичный разделитель: принимать и запятую, и точку, нормализовать в точку на blur/input (частый UX-сбой для русскоязычных пользователей с `input[type=number]`)
- Слайдер и поле синхронизированы
- В summary аккордеона показывать температуру только если != 0.0 (чтобы не шумело)
- Значение сохраняется между сессиями (уже есть в PersistService)

### Изменения

| Файл | Что меняется |
|------|-------------|
| `src/index.html` | Добавить слайдер + числовое поле в секцию расшифровки |
| `src/main.ts` | Обработчики sync слайдера и поля, clamp/round, отображение в summary |
| `src/types/index.ts` | Поле `temperature` уже есть в `PipelineConfig` — без изменений |
| `src/services/PersistService.ts` | Поле уже есть — без изменений |
| `src-tauri/src/commands.rs` | Добавить `temperature` в `FullPipelineRequest` и `TranscribeSegmentsRequest`; убрать хардкод `0.0` в сборке `TranscriptionOptions` (строка 838); пробросить в `PipelineSettingsData` (уже есть) |
| `src-tauri/src/pipeline/orchestrator.rs` | Уже пробрасывает `temperature` — без изменений |

### Ключевой путь данных (UI → API)

1. `main.ts` читает значение из UI → передаёт в `FullPipelineRequest`
2. `run_full_transcription_pipeline` → строит `TranscribeSegmentsRequest` с `temperature`
3. `transcribe_segments` → строит `TranscriptionOptions` с `request.temperature` вместо `0.0`
4. `TranscriptionEngine::process_chunk` → `GeminiClient::transcribe` с `temperature`
5. `client.rs` → отправляет в `GenerationConfig.temperature`

---

## Фича 2: Выбор режима диаризации

### Проблема

При включении диаризации всегда используется промпт для судебных заседаний. Нет универсального варианта.

### Решение

Выпадающий список (select) с двумя вариантами, появляющийся когда включён чекбокс «Определение говорящих».

- **Универсальный** (по умолчанию) — общий промпт для любых записей
- **Судебное заседание** — текущий промпт

### Универсальный промпт

Структурно аналогичен судебному:
- Те же правила очистки речи (филлеры, заикания, фальстарты)
- Тот же формат вывода: `[HH:MM:SS.mmm] Спикер: текст`
- Спикеры по умолчанию: «Спикер 1», «Спикер 2»...
- Если собеседник представился или его явно назвали — использовать имя далее
- Запрет на выдумывание имён и ролей
- НИКОГДА не пропускать метку говорящего — каждая реплика ОБЯЗАНА иметь префикс с обозначением спикера (аналогично court-промпту)
- Непрерывность между сегментами: если имя было установлено в предыдущем сегменте, использовать его дальше; если нет — оставаться на «Спикер N»

### system_instruction

Зависит от режима:
- **court**: «Ты — профессиональный судебный секретарь-стенографист» (как сейчас)
- **universal**: «Ты — профессиональный стенографист» / «You are a professional transcriptionist»

### Решение для language=auto

При `language=auto` используется русская версия промпта. Это сознательное решение — основная аудитория русскоязычная.

### Поведение UI

- Select скрыт, когда диаризация выключена
- Select появляется при включении диаризации
- По умолчанию: «Универсальный»
- Значение сохраняется между сессиями

### Изменения

| Файл | Что меняется |
|------|-------------|
| `src/index.html` | Добавить select с вариантами после чекбокса диаризации |
| `src/main.ts` | Show/hide select при toggle диаризации, привязка к настройкам, summary |
| `src/types/index.ts` | Добавить `diarization_mode: 'universal' \| 'court'` в `PipelineConfig` (строгий union type, не string) |
| `src/services/PersistService.ts` | Добавить `diarizationMode: 'universal' \| 'court'`, default `'universal'`; при загрузке валидировать значение — если не входит в набор, fallback на `'universal'` |
| `src-tauri/src/commands.rs` | Добавить `diarization_mode: String` в `FullPipelineRequest`, `TranscribeSegmentsRequest`, `PipelineSettingsData`; пробросить при сборке `TranscriptionOptions` (строка 832) и при создании `TranscribeSegmentsRequest` (строка 1374); парсить string → `DiarizationMode` с fallback на `Universal` |
| `src-tauri/src/gemini/transcription.rs` | Добавить `diarization_mode: DiarizationMode` в `TranscriptionOptions`; добавить enum `DiarizationMode { Universal, Court }` с `Default = Universal` и `from_str` с fallback на `Universal`; написать универсальный промпт (русский + английский); выбирать промпт по режиму в `build_prompt`; выбирать `system_instruction` по режиму в `build_system_instruction` |
| `src-tauri/src/pipeline/orchestrator.rs` | Добавить `diarization_mode` в `PipelineConfig`; пробросить в `build_transcription_options`; добавить в `calculate_config_hash` **только когда** `speaker_diarization = true` |

### Ключевой путь данных (UI → промпт)

1. `main.ts` → `FullPipelineRequest.diarization_mode`
2. `run_full_transcription_pipeline` → `TranscribeSegmentsRequest.diarization_mode`
3. `transcribe_segments` → `TranscriptionOptions.diarization_mode`
4. `build_prompt` → выбирает court/universal блок по `self.options.diarization_mode`
5. `build_system_instruction` → выбирает court/universal instruction

### Resume/checkpoint

`diarization_mode` включается в хэш конфига только когда `speaker_diarization = true`. Это предотвращает ложную инвалидацию чекпоинтов при смене режима, который не влияет на результат.

---

## Тесты

| Тест | Описание |
|------|----------|
| PersistService validation | `diarizationMode` сохраняется/загружается корректно, default = `'universal'` |
| Проброс temperature | temperature из request доходит до `TranscriptionOptions` (не хардкод) |
| Проброс diarization_mode | mode из request доходит до `TranscriptionOptions` |
| Prompt: universal RU | При `diarization_mode=universal` + `language=ru` генерируется универсальный промпт на русском |
| Prompt: universal EN | При `diarization_mode=universal` + `language=en` генерируется универсальный промпт на английском |
| Prompt: court RU/EN | Существующие промпты не сломаны |
| system_instruction по режиму | court → «судебный секретарь», universal → «стенографист» |
| Диаризация выключена | При `speaker_diarization=false` режим диаризации игнорируется |
| Config hash | Смена `diarization_mode` при выключенной диаризации не меняет хэш |
