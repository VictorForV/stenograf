# Дизайн: Local Transcription Provider для основного Stenograf

Дата: 2026-03-10

## Цель

Задокументировать требования к реализации слоя `transcription provider` в основном приложении `stenograf`, чтобы оно могло работать в двух режимах:

- `Gemini Cloud`
- `Local Server` (`stenograf-locald`)

Документ фиксирует:

- где должен проходить абстрактный слой провайдера;
- какие вызовы должен делать `LocalServerProvider`;
- какие типы запросов и ответов участвуют в интеграции;
- как должны храниться и использоваться API-ключи;
- какие ограничения есть у первой версии local mode.

## Проблема

Сейчас основной `stenograf` жёстко завязан на Gemini:

- UI явно называет модель и ключ Gemini;
- `SecureStorage` хранит только `gemini_api_key`;
- `run_full_transcription_pipeline` и `transcribe_segments` строят Gemini-specific flow;
- pipeline смешивает в одном месте:
  - выбор провайдера,
  - настройки распознавания,
  - split/transcribe/merge,
  - экспорт результата.

Это плохо подходит для `stenograf-locald`, потому что его API сейчас не chunk-based, а job-based:

- файл целиком загружается на сервер;
- сервер сам ставит задачу в очередь;
- клиент ждёт `job status`;
- готовый результат забирается отдельным запросом.

Из этого следует ключевое требование: `Local Server` нельзя корректно интегрировать как "ещё один клиент рядом с GeminiClient" на уровне чанка.

## Ключевое архитектурное решение

### 1. Абстракция провайдера должна жить на уровне whole-run, а не chunk-level

Слой провайдера должен подключаться над текущим full-pipeline flow, а не внутри `GeminiClient` и не внутри `process_chunk`.

Причина:

- `GeminiProvider` работает по схеме "локально делим файл -> локально вызываем API по чанкам -> локально мерджим";
- `LocalServerProvider` работает по схеме "отправляем исходный файл -> ждём job -> получаем готовый текст".

Это два разных транспортных протокола и два разных execution model.

### 2. Экспорт результата должен считаться responsibility приложения, а не провайдера

`output_format`, `timecode_format`, `include_extended_info`, `output_path`, `file_name` не должны быть частью обязательного provider contract.

Провайдер должен возвращать результат распознавания в нормализованном виде, а приложение уже решает:

- как его показать в UI;
- как сохранить;
- как сделать export.

Для `GeminiProvider` это совпадает с текущим поведением.
Для `LocalServerProvider` это особенно важно, потому что `stenograf-locald` сейчас возвращает только итоговый текст, а не набор сегментов и не структуру для SRT.

## Рекомендуемый контракт провайдера

Ниже не финальная сигнатура по именам, а design contract: что именно должно уметь abstraction layer.

```rust
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ProviderId {
    GeminiCloud,
    LocalServer,
}

#[derive(Debug, Clone)]
pub struct ProviderRunRequest {
    pub input_file: PathBuf,
    pub language: Option<String>,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub diarization_mode: Option<String>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub context_window: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderRunResult {
    pub final_text: String,
    pub segments: Vec<SegmentInfo>,
    pub transcriptions: Vec<TranscriptionResult>,
    pub usage_summary: Option<UsageSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderHealth {
    pub ok: bool,
    pub provider: ProviderId,
    pub endpoint: Option<String>,
    pub account_label: Option<String>,
    pub message: String,
}

#[async_trait]
pub trait TranscriptionProvider: Send + Sync {
    fn id(&self) -> ProviderId;
    fn display_name(&self) -> &'static str;
    async fn test_connection(&self, config: &ProviderConfig) -> Result<ProviderHealth>;
    async fn run(
        &self,
        config: &ProviderConfig,
        request: ProviderRunRequest,
        event_tx: mpsc::Sender<PipelineEvent>,
    ) -> Result<ProviderRunResult>;
}
```

### Что принципиально важно в этом контракте

- `ProviderRunRequest` содержит только transcription concerns.
- Export concerns в trait не входят.
- `ProviderRunResult` обязан иметь `final_text`.
- `segments`, `transcriptions`, `usage_summary` могут быть пустыми или `None`, если провайдер их не отдаёт.

Это позволяет:

- Gemini вернуть богатый локальный pipeline result;
- Local Server вернуть только итоговый текст и базовый прогресс.

## Capability-модель

Провайдеры не обладают одинаковыми возможностями. Это должно быть явно описано в коде и в UI.

### Матрица возможностей для первой версии

| Возможность | Gemini Cloud | Local Server |
|---|---|---|
| Выбор модели | yes | no |
| Выбор языка | yes | no |
| Включение таймкодов | yes | no |
| Диаризация on/off | yes | yes |
| Режим диаризации (`universal` / `court`) | yes | no |
| Temperature | yes | no |
| Context window | yes | no |
| Live usage summary | yes | no |
| Сегменты/чанки в UI | yes | no |
| TXT export | yes | yes |
| SRT export | yes | no |
| Markdown export | yes | limited / no |

### Следствие для UI

При выборе `Local Server` UI должен не "делать вид", что все текущие Gemini-настройки поддерживаются, а явно скрывать или дизейблить неподдерживаемые поля.

## ProviderConfig: что должно храниться отдельно от pipeline settings

Для provider layer нужен отдельный конфиг провайдера.

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub provider: ProviderId,
    pub local_server_url: Option<String>,
}
```

### Где что хранится

В `PersistService`:

- `provider` (`gemini_cloud` / `local_server`)
- `localServerUrl`
- обычные несекретные настройки UI

В secure storage / keyring:

- `gemini_api_key`
- `local_server_api_key`

Нельзя хранить ключ `Local Server` в `localStorage`, export JSON настроек или в plain-text конфиге фронтенда.

## API-ключи: требования

### 1. Ключи Gemini и Local Server должны быть полностью разделены

Нельзя:

- переиспользовать один и тот же storage slot;
- валидировать local key Gemini-regex'ом;
- отправлять Gemini key в `stenograf-locald`;
- отправлять local key в Google API.

### 2. Secure storage должен стать provider-aware

Вместо текущего hardcoded Gemini flow нужны provider-aware операции:

```rust
save_provider_api_key(provider: ProviderId, api_key: String)
remove_provider_api_key(provider: ProviderId)
get_provider_api_key_status(provider: ProviderId) -> ApiKeyStatus
```

Рекомендуемое отображение на keyring entry:

- service: `stenograf`
- account: `gemini_api_key`
- account: `local_server_api_key`

### 3. Валидация ключа Local Server должна быть слабой и provider-specific

Текущая валидация в `SecureStorage` заточена под Gemini-ключи и не подходит для server-issued ключей `stenograf-locald`.

Требование:

- для local key не использовать Gemini regex;
- минимально допустимо проверять только `non-empty`;
- допустимо проверять `starts_with("sl_")`;
- источником истины считается не regex, а успешный `GET /v1/auth/me`.

### 4. Test Connection обязан проверять не только URL, но и auth

Проверка соединения для `Local Server` должна состоять из двух шагов:

1. `GET /healthz` без авторизации
2. `GET /v1/auth/me` с `Authorization: Bearer <local_server_api_key>`

Только успешное прохождение обоих шагов считается валидным connection test.

## HTTP-контракт Local Server Provider

Базовый URL:

- сохраняется как пользовательская настройка;
- при использовании нормализуется: без завершающего `/`.

### 1. Health check

**Request**

```http
GET {base_url}/healthz
```

**Expected response**

```json
{
  "service": "stenograf-locald",
  "version": "0.x.y",
  "status": "ok"
}
```

### 2. Auth check

**Request**

```http
GET {base_url}/v1/auth/me
Authorization: Bearer <local_server_api_key>
```

**Expected response**

```json
{
  "role": "user",
  "key_name": "desktop-client",
  "key_prefix": "sl_abcd1234"
}
```

### 3. Создание job

`LocalServerProvider` не делит файл на чанки локально. Он отправляет исходный файл как multipart upload.

**Request**

```http
POST {base_url}/v1/jobs
Authorization: Bearer <local_server_api_key>
Content-Type: multipart/form-data
```

**Multipart fields**

- `file`: бинарный файл, обязательный
- `diarization`: строка `"true"` / `"false"` или `"1"` / `"0"`, опционально

`LocalServerProvider` обязан отправлять:

- `diarization=true`, если в приложении включена диаризация;
- `diarization=false`, если выключена.

Не надо полагаться на server default, потому что это делает поведение UI неявным.

**Expected response**

```json
{
  "id": "uuid",
  "status": "pending",
  "file_name": "meeting.wav",
  "asr_model": "gigaam-v3",
  "diarization": true,
  "progress": 0.0,
  "result_text": null,
  "error_message": null
}
```

### 4. Получение статуса job

**Request**

```http
GET {base_url}/v1/jobs/{job_id}
Authorization: Bearer <local_server_api_key>
```

**Relevant fields**

- `status`: `pending` | `processing` | `completed` | `failed` | `cancelled`
- `progress`: `0.0..1.0`
- `error_message`
- `result_text` (может быть `null` до завершения)

### 5. Получение результата

**Request**

```http
GET {base_url}/v1/jobs/{job_id}/result
Authorization: Bearer <local_server_api_key>
```

**Expected response**

```json
{
  "job_id": "uuid",
  "text": "final transcription text"
}
```

### 6. WebSocket для прогресса: optional, не MVP

`stenograf-locald` уже умеет WS:

```http
GET {base_url}/v1/ws
Sec-WebSocket-Protocol: bearer.<local_server_api_key>
```

Поддерживаемые события:

- `job_progress`
- `job_completed`
- `job_failed`

Но для первой реализации provider layer достаточно polling по `GET /v1/jobs/{id}`.

Причины:

- polling проще внедрить в существующий Tauri flow;
- не нужен отдельный websocket lifecycle;
- авторизация у WS отдельная и отличается от HTTP.

## Mapping UI settings -> Local Server requests

### Поддерживаемые поля в v1

| Поле UI | Использование в Local Provider |
|---|---|
| `selectedFile` | загружается как `multipart file` |
| `speakerDiarization` | маппится в `multipart diarization` |
| `outputPath` | используется только приложением при сохранении результата |
| `outputFileName` | используется только приложением при сохранении результата |

### Поля, которые в v1 должны считаться unsupported

| Поле UI | Причина |
|---|---|
| `model` | `POST /v1/jobs` не принимает модель в request |
| `language` | серверный API не принимает язык |
| `includeTimestamps` | сервер не возвращает structured timestamps |
| `diarizationMode` | сервер принимает только boolean diarization |
| `temperature` | серверный API не принимает temperature |
| `contextWindow` | server-side pipeline не принимает context window |
| `maxChunkDuration` | сегментация управляется сервером, не клиентом |
| `useSilenceDetection` | серверный API не принимает этот флаг |
| `useCache` | server-side detail, а не client API |
| `autoCleanup` | client-local pipeline detail |
| `saveIntermediate` | client-local pipeline detail |

### Требование к поведению

Если провайдер `Local Server` выбран, приложение не должно silently ignore эти поля.

Нужно одно из двух:

1. скрыть/disable эти настройки в UI;
2. явно пометить их как "не поддерживается для Local Server".

Первый вариант предпочтительнее.

## Export requirements для Local Server

`stenograf-locald` сейчас возвращает `final text`, но не отдаёт:

- массив сегментов;
- структурированные timestamps;
- пофайловые transcription artifacts;
- usage summary.

Из этого следуют ограничения первой версии:

- `TXT export` поддерживается;
- `SRT export` должен быть отключён;
- `Markdown export` допустим только как "save raw text to .md", если это явно оговорено в UI;
- `timecode format` не должен влиять на local mode.

Если нужен полноценный `SRT` или rich export, сначала нужно расширять API `stenograf-locald`, а не притворяться, что main app может это восстановить из plain text.

## Поведение LocalServerProvider в основном приложении

### Нормальный flow

1. Прочитать `provider=local_server`
2. Прочитать `localServerUrl` из persistent settings
3. Прочитать `local_server_api_key` из secure storage
4. Проверить `healthz`
5. Проверить `auth/me`
6. Отправить `POST /v1/jobs`
7. Poll `GET /v1/jobs/{id}` до terminal state
8. На `completed` запросить `GET /v1/jobs/{id}/result`
9. Вернуть `ProviderRunResult { final_text, segments: vec![], transcriptions: vec![], usage_summary: None }`
10. Приложение сохраняет результат в выбранный файл

### Terminal states

| Статус | Действие клиента |
|---|---|
| `completed` | забрать result |
| `failed` | показать `error_message` |
| `cancelled` | показать отмену как controlled failure |

### Polling requirements

- интервал: 1-2 секунды;
- общий timeout: должен быть длинным, потому что ASR может идти десятки минут;
- при network timeout не считать job автоматически failed;
- повторная попытка polling допустима, если `job_id` уже получен.

## Ошибки, которые должны быть явно различимы в UI

- `server_url` пустой или невалидный;
- нет local API key;
- сервер недоступен;
- `/healthz` отвечает не `stenograf-locald`;
- ключ невалиден (`401`);
- ключ есть, но нет доступа (`403`);
- `POST /v1/jobs` вернул `400`;
- job завершился как `failed`;
- job завершился как `cancelled`;
- `/result` запрошен до завершения;
- ответ сервера пришёл в неожиданном формате.

## Tauri-команды: требования к публичному слою

Чтобы не городить provider-specific UI логику поверх текущих Gemini-only команд, нужны provider-aware команды.

Минимально:

```rust
save_provider_api_key(provider: ProviderId, api_key: String)
remove_provider_api_key(provider: ProviderId)
get_provider_api_key_status(provider: ProviderId) -> ApiKeyStatus
test_provider_connection(provider: ProviderConfig) -> ProviderHealth
run_full_transcription_pipeline(...) // dispatcher by provider
```

### Что делать с текущими Gemini-only командами

Их можно:

- либо оставить как thin wrappers над provider-aware реализацией;
- либо убрать после миграции UI.

Но новые Local Server requirements не должны встраиваться в старые команды `save_api_key`, `remove_api_key`, `get_api_key_status` через скрытые if-else.

## Рекомендуемые изменения по файлам

| Файл | Изменение |
|---|---|
| `src-tauri/src/provider.rs` | новый trait + общие типы |
| `src-tauri/src/provider/gemini.rs` | адаптер над текущим Gemini flow |
| `src-tauri/src/provider/local.rs` | HTTP client для `stenograf-locald` |
| `src-tauri/src/commands.rs` | provider-aware команды, dispatch в `run_full_transcription_pipeline` |
| `src-tauri/src/security/encryption.rs` | provider-aware secure storage slots |
| `src/services/PersistService.ts` | `provider`, `localServerUrl` |
| `src/types/index.ts` | типы provider settings / connection status |
| `src/index.html` | toggle provider + local server settings |
| `src/main.ts` | provider-specific UI state, test connection, run dispatch |

## Тесты

### Rust

- `SecureStorage` хранит `gemini_api_key` и `local_server_api_key` раздельно
- Local provider нормализует `base_url`
- Local provider строит `Authorization: Bearer ...`
- Local provider строит multipart с `file` и `diarization`
- Local provider корректно обрабатывает `pending -> processing -> completed`
- Local provider корректно обрабатывает `failed` и `cancelled`
- `test_connection` требует успеха и у `healthz`, и у `auth/me`

### Frontend

- выбор `Local Server` скрывает Gemini-only controls
- `serverUrl` сохраняется между сессиями
- local API key не попадает в `localStorage`
- кнопка запуска недоступна без URL и без local key в local mode
- `Test Connection` показывает осмысленный результат

## Что не входит в v1

- управление моделями `stenograf-locald` из основного `stenograf`;
- работа с admin endpoints (`/v1/models`, `/v1/auth/keys`);
- live token/cost usage для local provider;
- восстановление segment list в UI для local provider;
- полноценный `SRT` export без изменений API сервера.

## Итог

Для `Local Server` нужен не "ещё один GeminiClient", а отдельный `TranscriptionProvider`, который:

- живёт на уровне whole-run execution;
- использует job-based HTTP API;
- работает с отдельным local API key;
- не принимает на себя экспортные обязанности;
- явно декларирует меньший набор возможностей по сравнению с Gemini.

Это самый прямой путь, который не ломает текущую Gemini-ветку и не заставляет local mode притворяться fully compatible там, где API этого не поддерживает.

---

## Appendix A: Полный API Reference stenograf-locald

Справочник по всем эндпоинтам сервера, включая те, которые не нужны для v1 интеграции.

### Сводная таблица эндпоинтов

| Endpoint | Method | Auth | Loopback Only | Purpose |
|----------|--------|------|---------------|---------|
| `/healthz` | GET | — | — | Health check |
| `/v1/auth/keys` | POST | Admin | — | Создать API-ключ |
| `/v1/auth/keys` | GET | Admin | — | Список ключей |
| `/v1/auth/keys/{id}` | DELETE | Admin | — | Отозвать ключ |
| `/v1/auth/me` | GET | User+ | — | Информация о текущем ключе |
| `/v1/jobs` | POST | User+ | — | Отправить файл на транскрипцию |
| `/v1/jobs` | GET | User+ | — | Список job'ов текущего ключа |
| `/v1/jobs/{id}` | GET | User+ | — | Статус job'а |
| `/v1/jobs/{id}/result` | GET | User+ | — | Результат транскрипции |
| `/v1/jobs/{id}/cancel` | POST | User+ | — | Отменить pending job |
| `/v1/config` | GET | Admin | — | Текущая конфигурация |
| `/v1/config` | PUT | Admin | — | Обновить конфигурацию |
| `/v1/models` | GET | Admin | — | Список моделей |
| `/v1/models/{id}/install` | POST | Admin | — | Установить модель (async) |
| `/v1/models/{id}` | DELETE | Admin | — | Удалить модель |
| `/v1/models/{id}/progress` | GET | Admin | — | Прогресс установки модели |
| `/v1/stats/system` | GET | User+ | — | Системные метрики |
| `/v1/stats/history` | GET | User+ | — | Историческая статистика |
| `/v1/stats/usage` | GET | Admin | — | Usage per key |
| `/v1/tray/status` | GET | — | **Yes** | Статус для tray app |
| `/v1/tray/shutdown` | POST | Token | **Yes** | Graceful shutdown |
| `/v1/ws` | GET | WS Protocol | — | WebSocket stream |

### Аутентификация

**HTTP:** `Authorization: Bearer <api_key>`

**WebSocket:** `Sec-WebSocket-Protocol: bearer.<api_key>`

**Формат ключа:** `sl_<uuid_first_8>_<24_random_alphanumeric>`

**Хранение:** SHA-256 hash в БД, полный ключ показывается только при создании.

**Роли:**
- `user` — транскрипция, свои job'ы, системная статистика
- `admin` — всё вышеперечисленное + управление ключами, конфигурацией, моделями

**Bootstrap:** `stenograf-locald --bootstrap-admin` или автоматически при первом запуске (ключ записывается в `initial-admin-key.txt`).

### Admin-эндпоинты (не нужны для v1 интеграции)

#### POST /v1/auth/keys — создать ключ

```json
// Request
{
  "name": "desktop-client",
  "role": "user",
  "max_minutes_per_day": null,
  "max_file_size_mb": null,
  "priority": 0
}

// Response
{
  "id": "uuid",
  "name": "desktop-client",
  "key_prefix": "sl_abcd1234",
  "api_key": "sl_abcd1234_xxxxxxxxxxxxxxxxxxxxxxxx",
  "role": "user"
}
```

#### GET /v1/auth/keys — список ключей

```json
[
  {
    "id": "uuid",
    "name": "desktop-client",
    "key_prefix": "sl_abcd1234",
    "role": "user",
    "created_at": "2026-03-10T12:00:00Z",
    "revoked_at": null,
    "max_minutes_per_day": null,
    "max_file_size_mb": null,
    "priority": 0
  }
]
```

#### DELETE /v1/auth/keys/{id} — отозвать ключ

Ответ: `204 No Content`

#### GET /v1/config — текущая конфигурация

```json
{
  "queue": {
    "max_concurrent_jobs": 4,
    "per_key_parallelism": 2
  },
  "defaults": {
    "asr_model": "gigaam-v3-onnx",
    "diarization_model": "pyannote.speaker-diarization-3.0",
    "device": "cuda"
  },
  "server": {
    "tls_enabled": false
  }
}
```

#### PUT /v1/config — обновить конфигурацию

Request body: любые поля из `GET /v1/config`, partial update.

#### GET /v1/models — список моделей

```json
[
  {
    "id": "gigaam-v3-onnx",
    "name": "GigaAM v3",
    "kind": "asr",
    "version": "1.0",
    "runtime": "onnx",
    "install_state": "installed",
    "install_path": "/path/to/model",
    "download_progress": null,
    "installed_at": "2026-03-10T12:00:00Z",
    "last_error": null
  }
]
```

#### POST /v1/models/{id}/install — установить модель

Ответ: `202 Accepted` (async task).

#### DELETE /v1/models/{id} — удалить модель

Ответ: `204 No Content`

#### GET /v1/models/{id}/progress — прогресс установки

```json
{
  "id": "gigaam-v3-onnx",
  "install_state": "downloading",
  "download_progress": 0.75,
  "last_error": null
}
```

### Статистика

#### GET /v1/stats/system

```json
{
  "cpu_percent": 42.5,
  "ram_used_mb": 8192,
  "ram_total_mb": 16384,
  "gpu_percent": 75.0,
  "gpu_vram_used_mb": 4096,
  "gpu_vram_total_mb": 8192,
  "active_jobs": 1,
  "queue_length": 3
}
```

#### GET /v1/stats/history?period=24h

Массив time-series данных.

#### GET /v1/stats/usage?period=7d (Admin)

```json
{
  "per_key": [
    {
      "api_key_id": "uuid",
      "key_name": "desktop-client",
      "key_prefix": "sl_abcd1234",
      "jobs_completed": 42,
      "jobs_failed": 2,
      "total_minutes": 180.5,
      "total_bytes": 1073741824
    }
  ],
  "daily": [
    {
      "date": "2026-03-10",
      "jobs_completed": 5,
      "jobs_failed": 0
    }
  ]
}
```

### Tray-эндпоинты (loopback only)

#### GET /v1/tray/status

```json
{
  "status": "ok",
  "version": "0.1.0",
  "active_jobs": 1,
  "queue_length": 3
}
```

#### POST /v1/tray/shutdown

Требует header `X-Shutdown-Token: <token>` (из env `STENOGRAF_SHUTDOWN_TOKEN`).

```json
{
  "status": "shutting_down"
}
```

### WebSocket: все типы событий

Подключение: `GET /v1/ws` с `Sec-WebSocket-Protocol: bearer.<api_key>`

#### job_progress

```json
{
  "type": "job_progress",
  "job_id": "uuid",
  "progress": 0.5,
  "stage": "converting|segmenting|transcribing|diarizing|merging",
  "partial_text": "partial result or null"
}
```

#### job_completed

```json
{
  "type": "job_completed",
  "job_id": "uuid"
}
```

#### job_failed

```json
{
  "type": "job_failed",
  "job_id": "uuid",
  "error": "error message"
}
```

#### system_stats

```json
{
  "type": "system_stats",
  "cpu_percent": 42.5,
  "ram_used_mb": 8192,
  "ram_total_mb": 16384,
  "gpu_percent": 75.0,
  "gpu_vram_used_mb": 4096,
  "gpu_vram_total_mb": 8192,
  "queue_length": 3,
  "active_jobs": 1
}
```

#### model_progress

```json
{
  "type": "model_progress",
  "model_id": "gigaam-v3-onnx",
  "progress": 0.75,
  "artifact": "model.onnx"
}
```

#### model_installed

```json
{
  "type": "model_installed",
  "model_id": "gigaam-v3-onnx"
}
```

#### model_failed

```json
{
  "type": "model_failed",
  "model_id": "gigaam-v3-onnx",
  "error": "download timeout"
}
```

### Ошибки

Все ошибки возвращают JSON:

```json
{
  "error": "description"
}
```

| HTTP Code | Значение |
|-----------|----------|
| 400 | Невалидный ввод |
| 401 | Нет или невалидный API-ключ |
| 403 | Недостаточно прав / не владелец / не loopback |
| 404 | Ресурс не найден |
| 429 | Превышена квота |
| 500 | Ошибка сервера |

### CORS

`Access-Control-Allow-Origin: *` — все origins разрешены.

### Сеть

- Default bind: `127.0.0.1:3470` (loopback)
- LAN: пользователь настраивает `listen_addr = "0.0.0.0:3470"`
- TLS: опционально, настраивается на стороне сервера
- Service discovery: нет, URL вводится вручную
