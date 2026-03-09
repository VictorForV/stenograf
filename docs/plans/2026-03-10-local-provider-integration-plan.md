# Local Server Provider Integration — Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Add Local Server (stenograf-locald) as a second transcription provider alongside Gemini Cloud.

**Architecture:** Provider abstraction at whole-run level. Backend gets provider-aware secure storage, HTTP client for stenograf-locald, and dispatch in pipeline command. Frontend gets segmented control for provider switching, provider-scoped settings, and adapted execution area.

**Tech Stack:** Rust (Tauri 1.5, reqwest with multipart, keyring 2.0), TypeScript (vanilla, no framework), CSS.

**Design docs:**
- `docs/plans/2026-03-10-phase12-integration-spec.md` — technical contract
- `docs/plans/2026-03-10-local-provider-ui-design.md` — UI/UX decisions

---

## Phase 1: Backend — Provider Types & Secure Storage

### Task 1: Create provider types module

**Files:**
- Create: `src-tauri/src/provider.rs`
- Modify: `src-tauri/src/main.rs` (add `mod provider;`)

**Step 1: Create `src-tauri/src/provider.rs` with core types**

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    GeminiCloud,
    LocalServer,
}

impl ProviderId {
    /// Keyring account name for this provider's API key.
    pub fn keyring_account(&self) -> &'static str {
        match self {
            ProviderId::GeminiCloud => "gemini_api_key",
            ProviderId::LocalServer => "local_server_api_key",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ProviderId::GeminiCloud => "Gemini Cloud",
            ProviderId::LocalServer => "Local Server",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderHealth {
    pub ok: bool,
    pub provider: ProviderId,
    pub endpoint: Option<String>,
    pub server_version: Option<String>,
    pub account_label: Option<String>,
    pub message: String,
}
```

**Step 2: Register module in main.rs**

Add `mod provider;` after existing module declarations in `src-tauri/src/main.rs`.

**Step 3: Run cargo check**

Run: `cd src-tauri && cargo check`
Expected: compiles without errors.

**Step 4: Commit**

```bash
git add src-tauri/src/provider.rs src-tauri/src/main.rs
git commit -m "feat: add provider types module (ProviderId, ProviderHealth)"
```

---

### Task 2: Make SecureStorage provider-aware

**Files:**
- Modify: `src-tauri/src/security/encryption.rs`

Current state: All methods hardcode `"gemini_api_key"` as keyring account. We need provider-parameterized methods while keeping backward compatibility.

**Step 1: Add provider-aware methods to SecureStorage**

Add these methods to the `impl SecureStorage` block in `security/encryption.rs`, after the existing methods:

```rust
// --- Provider-aware API key management ---

pub async fn store_provider_key(&self, provider: crate::provider::ProviderId, key: &str) -> Result<()> {
    let account = provider.keyring_account();
    let entry = Entry::new(&self.service_name, account)
        .map_err(|e| anyhow!("Failed to create keyring entry for {}: {}", account, e))?;
    entry
        .set_password(key)
        .map_err(|e| anyhow!("Failed to store key for {}: {}", account, e))?;
    Ok(())
}

pub async fn retrieve_provider_key(&self, provider: crate::provider::ProviderId) -> Result<String> {
    let account = provider.keyring_account();
    let entry = Entry::new(&self.service_name, account)
        .map_err(|e| anyhow!("Failed to create keyring entry for {}: {}", account, e))?;
    entry
        .get_password()
        .map_err(|e| anyhow!("Failed to retrieve key for {}: {}", account, e))
}

pub async fn delete_provider_key(&self, provider: crate::provider::ProviderId) -> Result<()> {
    let account = provider.keyring_account();
    let entry = Entry::new(&self.service_name, account)
        .map_err(|e| anyhow!("Failed to create keyring entry for {}: {}", account, e))?;
    match entry.delete_password() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()), // Already gone — not an error
        Err(e) => Err(anyhow!("Failed to delete key for {}: {}", account, e)),
    }
}

pub async fn has_provider_key(&self, provider: crate::provider::ProviderId) -> bool {
    self.retrieve_provider_key(provider).await.is_ok()
}

pub fn validate_provider_key_format(&self, provider: crate::provider::ProviderId, key: &str) -> bool {
    match provider {
        crate::provider::ProviderId::GeminiCloud => self.validate_key_format(key),
        crate::provider::ProviderId::LocalServer => {
            // Local server keys: non-empty, optionally starts with "sl_"
            !key.trim().is_empty()
        }
    }
}
```

**Step 2: Run cargo check**

Run: `cd src-tauri && cargo check`
Expected: compiles without errors.

**Step 3: Commit**

```bash
git add src-tauri/src/security/encryption.rs
git commit -m "feat: add provider-aware key storage methods to SecureStorage"
```

---

### Task 3: Provider-aware Tauri commands for API keys

**Files:**
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/main.rs` (register new commands)

**Step 1: Add new commands in commands.rs**

Add after existing `get_api_key_status` function (around line 1370):

```rust
use crate::provider::ProviderId;

#[tauri::command]
pub async fn save_provider_api_key(provider: ProviderId, api_key: String) -> Result<(), String> {
    let storage = SecureStorage::new();
    if !storage.validate_provider_key_format(provider, &api_key) {
        return Err("Invalid API key format".to_string());
    }
    storage
        .store_provider_key(provider, &api_key)
        .await
        .map_err(|e| format!("Failed to save key: {}", e))
}

#[tauri::command]
pub async fn remove_provider_api_key(provider: ProviderId) -> Result<(), String> {
    let storage = SecureStorage::new();
    storage
        .delete_provider_key(provider)
        .await
        .map_err(|e| format!("Failed to remove key: {}", e))
}

#[tauri::command]
pub async fn get_provider_api_key_status(provider: ProviderId) -> Result<ApiKeyStatus, String> {
    let storage = SecureStorage::new();
    let stored = storage.has_provider_key(provider).await;
    let valid = if stored {
        match storage.retrieve_provider_key(provider).await {
            Ok(key) => storage.validate_provider_key_format(provider, &key),
            Err(_) => false,
        }
    } else {
        false
    };
    Ok(ApiKeyStatus { stored, valid })
}
```

**Step 2: Register commands in main.rs**

In the `tauri::Builder` invoke_handler, add the three new commands:
`save_provider_api_key`, `remove_provider_api_key`, `get_provider_api_key_status`

**Step 3: Run cargo check**

Run: `cd src-tauri && cargo check`
Expected: compiles without errors.

**Step 4: Commit**

```bash
git add src-tauri/src/commands.rs src-tauri/src/main.rs
git commit -m "feat: add provider-aware API key Tauri commands"
```

---

## Phase 2: Backend — Local Server HTTP Client

### Task 4: Local Server HTTP client

**Files:**
- Create: `src-tauri/src/local_server.rs`
- Modify: `src-tauri/src/main.rs` (add `mod local_server;`)

**Step 1: Create the client module**

```rust
use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

// --- Response types from stenograf-locald ---

#[derive(Debug, Deserialize)]
pub struct HealthResponse {
    pub service: String,
    pub version: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct AuthMeResponse {
    pub role: String,
    pub key_name: String,
    pub key_prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResponse {
    pub id: String,
    pub status: String,
    pub file_name: Option<String>,
    pub asr_model: Option<String>,
    pub diarization: Option<bool>,
    pub progress: Option<f64>,
    pub result_text: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct JobResultResponse {
    pub job_id: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
struct ErrorResponse {
    pub error: String,
}

// --- Client ---

pub struct LocalServerClient {
    client: Client,
    base_url: String,
    api_key: String,
}

impl LocalServerClient {
    pub fn new(base_url: &str, api_key: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        let client = Client::builder()
            .timeout(Duration::from_secs(600)) // 10 min for large uploads
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            base_url,
            api_key: api_key.to_string(),
        }
    }

    /// GET /healthz — no auth required
    pub async fn health_check(&self) -> Result<HealthResponse> {
        let url = format!("{}/healthz", self.base_url);
        let resp = self.client.get(&url).send().await
            .map_err(|e| anyhow!("Server unavailable: {}", e))?;

        if !resp.status().is_success() {
            return Err(anyhow!("Health check failed: HTTP {}", resp.status()));
        }

        let health: HealthResponse = resp.json().await
            .map_err(|e| anyhow!("Unexpected response format: {}", e))?;

        if health.service != "stenograf-locald" {
            return Err(anyhow!(
                "Not a stenograf-locald server (service: {})",
                health.service
            ));
        }

        Ok(health)
    }

    /// GET /v1/auth/me — verifies API key
    pub async fn auth_check(&self) -> Result<AuthMeResponse> {
        let url = format!("{}/v1/auth/me", self.base_url);
        let resp = self.client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| anyhow!("Server unavailable: {}", e))?;

        let status = resp.status();
        if status.as_u16() == 401 {
            return Err(anyhow!("Invalid API key (401)"));
        }
        if status.as_u16() == 403 {
            return Err(anyhow!("Access denied (403)"));
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Auth check failed: HTTP {} — {}", status, body));
        }

        resp.json().await
            .map_err(|e| anyhow!("Unexpected response format: {}", e))
    }

    /// POST /v1/jobs — upload file, create transcription job
    pub async fn create_job(&self, file_path: &Path, diarization: bool) -> Result<JobResponse> {
        let url = format!("{}/v1/jobs", self.base_url);

        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio.wav")
            .to_string();

        let file_bytes = tokio::fs::read(file_path).await
            .map_err(|e| anyhow!("Failed to read file: {}", e))?;

        let file_part = reqwest::multipart::Part::bytes(file_bytes)
            .file_name(file_name)
            .mime_str("application/octet-stream")?;

        let form = reqwest::multipart::Form::new()
            .part("file", file_part)
            .text("diarization", if diarization { "true" } else { "false" });

        let resp = self.client
            .post(&url)
            .bearer_auth(&self.api_key)
            .multipart(form)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to upload file: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Job creation failed: HTTP {} — {}", status, body));
        }

        resp.json().await
            .map_err(|e| anyhow!("Unexpected response format: {}", e))
    }

    /// GET /v1/jobs/{id} — poll job status
    pub async fn get_job_status(&self, job_id: &str) -> Result<JobResponse> {
        let url = format!("{}/v1/jobs/{}", self.base_url, job_id);
        let resp = self.client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to get job status: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Job status failed: HTTP {} — {}", status, body));
        }

        resp.json().await
            .map_err(|e| anyhow!("Unexpected response format: {}", e))
    }

    /// GET /v1/jobs/{id}/result — get final transcription text
    pub async fn get_job_result(&self, job_id: &str) -> Result<JobResultResponse> {
        let url = format!("{}/v1/jobs/{}/result", self.base_url, job_id);
        let resp = self.client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to get job result: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Job result failed: HTTP {} — {}", status, body));
        }

        resp.json().await
            .map_err(|e| anyhow!("Unexpected response format: {}", e))
    }
}
```

**Step 2: Register module in main.rs**

Add `mod local_server;` in `src-tauri/src/main.rs`.

**Step 3: Run cargo check**

Run: `cd src-tauri && cargo check`
Expected: compiles without errors.

**Step 4: Commit**

```bash
git add src-tauri/src/local_server.rs src-tauri/src/main.rs
git commit -m "feat: add Local Server HTTP client (health, auth, jobs)"
```

---

### Task 5: Test Connection Tauri command

**Files:**
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/main.rs` (register command)

**Step 1: Add test_provider_connection command**

```rust
use crate::local_server::LocalServerClient;
use crate::provider::{ProviderId, ProviderHealth};

#[tauri::command]
pub async fn test_provider_connection(provider: ProviderId, server_url: Option<String>) -> Result<ProviderHealth, String> {
    match provider {
        ProviderId::GeminiCloud => {
            // For Gemini, just check if key exists and has valid format
            let storage = SecureStorage::new();
            let has_key = storage.has_provider_key(ProviderId::GeminiCloud).await;
            Ok(ProviderHealth {
                ok: has_key,
                provider: ProviderId::GeminiCloud,
                endpoint: None,
                server_version: None,
                account_label: None,
                message: if has_key {
                    "API key configured".to_string()
                } else {
                    "No API key stored".to_string()
                },
            })
        }
        ProviderId::LocalServer => {
            let url = server_url.ok_or("Server URL is required")?;
            if url.trim().is_empty() {
                return Err("Server URL is empty".to_string());
            }

            let storage = SecureStorage::new();
            let api_key = storage
                .retrieve_provider_key(ProviderId::LocalServer)
                .await
                .map_err(|_| "No Local Server API key saved".to_string())?;

            let client = LocalServerClient::new(&url, &api_key);

            // Step 1: health check
            let health = client.health_check().await.map_err(|e| e.to_string())?;

            // Step 2: auth check
            let auth = client.auth_check().await.map_err(|e| e.to_string())?;

            Ok(ProviderHealth {
                ok: true,
                provider: ProviderId::LocalServer,
                endpoint: Some(url),
                server_version: Some(health.version),
                account_label: Some(format!("{} ({})", auth.key_name, auth.key_prefix)),
                message: format!("Connected: stenograf-locald v{}", health.version),
            })
        }
    }
}
```

**Step 2: Register in main.rs invoke_handler**

Add `test_provider_connection` to the command list.

**Step 3: Run cargo check**

Run: `cd src-tauri && cargo check`
Expected: compiles without errors.

**Step 4: Commit**

```bash
git add src-tauri/src/commands.rs src-tauri/src/main.rs
git commit -m "feat: add test_provider_connection Tauri command"
```

---

### Task 6: Local Server pipeline execution

**Files:**
- Modify: `src-tauri/src/commands.rs`

This adds the Local Server branch to `run_full_transcription_pipeline`. The existing function takes `FullPipelineRequest` which has Gemini-specific fields. We need to:
1. Add `provider` and `local_server_url` fields to `FullPipelineRequest`
2. Branch the execution based on provider

**Step 1: Extend FullPipelineRequest**

In `commands.rs`, find `FullPipelineRequest` (around line 774) and add:

```rust
#[derive(Debug, Serialize, Deserialize)]
pub struct FullPipelineRequest {
    pub file_path: String,
    // Provider selection (NEW)
    #[serde(default = "default_provider")]
    pub provider: ProviderId,
    #[serde(default)]
    pub local_server_url: Option<String>,
    // Existing Gemini fields (unchanged)
    pub max_duration: u64,
    pub use_silence_detection: bool,
    pub model: String,
    pub language: String,
    pub include_timestamps: bool,
    pub speaker_diarization: bool,
    pub temperature: f32,
    pub diarization_mode: String,
    pub output_format: String,
    pub timecode_format: String,
    pub include_extended_info: bool,
    pub output_path: String,
    pub file_name: String,
}

fn default_provider() -> ProviderId {
    ProviderId::GeminiCloud
}
```

**Step 2: Add local server pipeline function**

Add a helper function in commands.rs:

```rust
async fn run_local_server_pipeline(
    window: &Window,
    request: &FullPipelineRequest,
) -> Result<FullPipelineResponse, String> {
    let server_url = request.local_server_url.as_deref()
        .ok_or("Local Server URL is required")?;

    let storage = SecureStorage::new();
    let api_key = storage
        .retrieve_provider_key(ProviderId::LocalServer)
        .await
        .map_err(|e| format!("No Local Server API key: {}", e))?;

    let client = LocalServerClient::new(server_url, &api_key);
    let file_path = std::path::Path::new(&request.file_path);

    // Stage 1: Uploading
    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "uploading",
        "status": "started",
        "message": "Uploading file to server..."
    }));

    let job = client.create_job(file_path, request.speaker_diarization)
        .await
        .map_err(|e| format!("Failed to create job: {}", e))?;

    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "uploading",
        "status": "completed",
        "message": "File uploaded"
    }));

    // Stage 2: Transcribing (polling)
    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "transcribing",
        "status": "started",
        "message": "Transcription in progress..."
    }));

    let mut consecutive_errors: u32 = 0;
    const MAX_CONSECUTIVE_ERRORS: u32 = 10;

    let final_job = loop {
        tokio::time::sleep(Duration::from_millis(1500)).await;

        let status = match client.get_job_status(&job.id).await {
            Ok(s) => {
                consecutive_errors = 0;
                s
            }
            Err(e) => {
                // Network errors during polling are NOT terminal (spec requirement).
                // Retry up to MAX_CONSECUTIVE_ERRORS before giving up.
                consecutive_errors += 1;
                log::warn!(
                    "Polling error ({}/{}): {}",
                    consecutive_errors, MAX_CONSECUTIVE_ERRORS, e
                );
                if consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    return Err(format!(
                        "Lost connection to server after {} retries: {}",
                        MAX_CONSECUTIVE_ERRORS, e
                    ));
                }
                let _ = window.emit("processing-progress", serde_json::json!({
                    "progress": -1,
                    "message": format!("Connection issue, retrying ({}/{})...", consecutive_errors, MAX_CONSECUTIVE_ERRORS)
                }));
                continue;
            }
        };

        // Emit progress
        if let Some(progress) = status.progress {
            let _ = window.emit("processing-progress", serde_json::json!({
                "progress": (progress * 100.0) as u32,
                "message": format!("Transcription: {:.0}%", progress * 100.0)
            }));
        }

        match status.status.as_str() {
            "completed" => break status,
            "failed" => {
                let msg = status.error_message.unwrap_or_else(|| "Unknown error".to_string());
                return Err(format!("Transcription failed: {}", msg));
            }
            "cancelled" => {
                return Err("Transcription was cancelled".to_string());
            }
            _ => continue, // pending, processing — keep polling
        }
    };

    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "transcribing",
        "status": "completed",
        "message": "Transcription complete"
    }));

    // Stage 3: Saving
    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "saving",
        "status": "started",
        "message": "Saving result..."
    }));

    // Get result text
    let result = client.get_job_result(&job.id)
        .await
        .map_err(|e| format!("Failed to get result: {}", e))?;

    // Write to file (match existing extension logic from export_merged_transcription)
    let output_dir = std::path::Path::new(&request.output_path);
    let known_extensions = ["txt", "srt", "md"];
    let file_name = if request.file_name
        .rsplit('.')
        .next()
        .map(|ext| known_extensions.contains(&ext))
        .unwrap_or(false)
    {
        request.file_name.clone()
    } else {
        format!("{}.txt", request.file_name)
    };
    let output_file = output_dir.join(&file_name);

    tokio::fs::write(&output_file, &result.text)
        .await
        .map_err(|e| format!("Failed to write output: {}", e))?;

    let final_output = output_file.to_string_lossy().to_string();

    let _ = window.emit("pipeline-stage", serde_json::json!({
        "stage": "saving",
        "status": "completed",
        "message": format!("Saved to {}", file_name)
    }));

    Ok(FullPipelineResponse {
        success: true,
        segments: vec![],
        transcriptions: vec![],
        final_output,
        message: "Local transcription complete".to_string(),
        usage_summary: None,
    })
}
```

**Step 3: Add provider dispatch to run_full_transcription_pipeline**

At the very beginning of the existing `run_full_transcription_pipeline` function body, add:

```rust
// Provider dispatch
if request.provider == ProviderId::LocalServer {
    return run_local_server_pipeline(&window, &request).await;
}

// ... existing Gemini flow continues unchanged ...
```

This requires adding `use std::time::Duration;` at the top of the file if not already present.

**Step 4: Run cargo check**

Run: `cd src-tauri && cargo check`
Expected: compiles without errors.

**Step 5: Commit**

```bash
git add src-tauri/src/commands.rs
git commit -m "feat: add Local Server pipeline execution with polling"
```

---

## Phase 3: Frontend — Types & PersistService

### Task 7: Update frontend types

**Files:**
- Modify: `src/types/index.ts`

**Step 1: Add provider types**

Add at the top of the file, after existing type definitions:

```typescript
// Provider types
export type ProviderId = 'gemini_cloud' | 'local_server';

export interface ProviderHealth {
  ok: boolean;
  provider: ProviderId;
  endpoint?: string;
  server_version?: string;
  account_label?: string;
  message: string;
}

// Local Server stage types
export type GeminiStage = 'splitting' | 'transcription' | 'merging';
export type LocalStage = 'uploading' | 'transcribing' | 'saving';
export type PipelineStage = GeminiStage | LocalStage;
```

**Step 2: Commit**

```bash
git add src/types/index.ts
git commit -m "feat: add provider types to frontend"
```

---

### Task 8: Provider-scoped PersistService

**Files:**
- Modify: `src/services/PersistService.ts`

**Step 1: Add provider fields to PipelineSettings**

Add to the `PipelineSettings` interface:

```typescript
// Provider selection
provider: 'gemini_cloud' | 'local_server';

// Local Server settings (used only when provider=local_server)
localServerUrl: string;
localSpeakerDiarization: boolean;
```

**Step 2: Add defaults**

Add to `DEFAULT_SETTINGS`:

```typescript
provider: 'gemini_cloud',
localServerUrl: '',
localSpeakerDiarization: false,
```

**Step 3: Fix getSettings() to merge stored data with defaults**

Current `getSettings()` returns the raw stored object directly, which means old localStorage
data missing new fields (`provider`, `localServerUrl`, `localSpeakerDiarization`) will cause
undefined access. Replace `getSettings()` with a merge-with-defaults approach:

```typescript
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
```

This is a critical migration fix: any old localStorage blob without the new provider fields
will get them from DEFAULT_SETTINGS on first load.

**Step 4: Add validation for new fields in validateSettings()**

```typescript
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
```

**Step 5: Commit**

```bash
git add src/services/PersistService.ts
git commit -m "feat: add provider-scoped fields to PersistService"
```

---

## Phase 4: Frontend — UI

### Task 9: CSS for segmented control and local server settings

**Files:**
- Modify: `src/style.css`

**Step 1: Add segmented control styles**

Add before the accordion styles section:

```css
/* ============================
   Segmented Control (Provider Selector)
   ============================ */
.segmented-control {
  display: flex;
  background: var(--bg-secondary);
  border: 1px solid var(--border-color);
  border-radius: 12px;
  padding: 3px;
  margin-bottom: 8px;
}

.segmented-control__btn {
  flex: 1;
  padding: 10px 16px;
  border: none;
  border-radius: 10px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 0.9rem;
  font-weight: 500;
  cursor: pointer;
  transition: all 0.2s ease;
  text-align: center;
}

.segmented-control__btn:hover {
  color: var(--text-primary);
}

.segmented-control__btn.active {
  background: var(--accent-primary);
  color: #fff;
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.3);
}

/* ============================
   Connection Status
   ============================ */
.connection-status {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 14px;
  border-radius: 10px;
  font-size: 0.85rem;
  line-height: 1.4;
}

.connection-status.status-success {
  background: var(--success-light);
  color: var(--success);
}

.connection-status.status-error {
  background: var(--danger-light);
  color: var(--danger);
}

.connection-status.status-idle {
  background: rgba(255, 255, 255, 0.03);
  color: var(--text-muted);
}

/* ============================
   Local Server Settings Block
   ============================ */
.local-settings {
  display: flex;
  flex-direction: column;
  gap: 20px;
  padding-top: 8px;
}

.local-settings .settings-grid {
  margin-bottom: 0;
}
```

**Step 2: Commit**

```bash
git add src/style.css
git commit -m "feat: add CSS for segmented control and local server settings"
```

---

### Task 10: HTML restructure — segmented control and local server panel

**Files:**
- Modify: `src/index.html`

**Step 1: Add segmented control and local server panel to settingsBlock**

Replace the `card-header` of `settingsBlock` and add provider panels. The existing accordion sections become wrapped in a `gemini-settings` div:

In `index.html`, replace the settings block header and add the segmented control + local panel:

```html
<!-- Block 2: Pipeline Settings -->
<section class="card" id="settingsBlock">
  <div class="card-header">
    <h2>Настройки</h2>
    <div class="segmented-control" id="providerSelector" style="margin-top: 12px;">
      <button class="segmented-control__btn active" data-provider="gemini_cloud">Gemini Cloud</button>
      <button class="segmented-control__btn" data-provider="local_server">Local Server</button>
    </div>
  </div>

  <!-- Gemini Cloud Settings (existing accordions) -->
  <div class="card-body" id="geminiSettings" style="padding-top: 0;">
    <!-- ... existing 3 accordion sections unchanged ... -->

    <!-- Gemini API Key (moved from launchBlock) -->
    <div style="padding-top: 16px; border-top: 1px solid var(--border-color);">
      <label class="form-label" for="geminiApiKeyInput">API ключ Gemini</label>
      <div class="api-input-group">
        <input type="password" class="form-input" id="geminiApiKeyInput" placeholder="AIza...">
        <button class="btn btn-secondary btn-small" id="saveGeminiKeyBtn">Сохранить</button>
        <button class="btn btn-secondary btn-small" id="removeGeminiKeyBtn">Удалить</button>
      </div>
      <div class="status status-warning" id="geminiKeyStatus" style="display: none;"></div>
    </div>
  </div>

  <!-- Local Server Settings -->
  <div class="card-body local-settings" id="localSettings" style="display: none;">
    <!-- Connection -->
    <div class="settings-grid">
      <div class="settings-group">
        <label class="form-label" for="localServerUrl">URL сервера</label>
        <input type="text" class="form-input" id="localServerUrl" placeholder="http://127.0.0.1:3470">
      </div>
      <div class="settings-group">
        <label class="form-label" for="localApiKeyInput">API ключ Local Server</label>
        <div class="api-input-group">
          <input type="password" class="form-input" id="localApiKeyInput" placeholder="sl_...">
          <button class="btn btn-secondary btn-small" id="saveLocalKeyBtn">Сохранить</button>
          <button class="btn btn-secondary btn-small" id="removeLocalKeyBtn">Удалить</button>
        </div>
      </div>
    </div>
    <div style="display: flex; align-items: center; gap: 12px;">
      <button class="btn btn-secondary btn-small" id="testConnectionBtn" disabled>Проверить подключение</button>
      <div class="connection-status status-idle" id="connectionStatus">Не проверено</div>
    </div>
    <div class="status status-warning" id="localKeyStatus" style="display: none;"></div>

    <!-- Diarization -->
    <div>
      <label class="form-checkbox">
        <input type="checkbox" id="localSpeakerDiarization">
        <div class="form-checkbox-label">
          <span class="form-checkbox-title">Определять спикеров</span>
          <span class="form-checkbox-desc">Различать разных говорящих в записи</span>
        </div>
      </label>
    </div>

    <!-- Output path & filename — shared with Gemini (same DOM elements) -->
    <!-- NOTE: outputPath and outputFileName are NOT duplicated here.
         They live in the Export accordion (Gemini panel) and are always visible
         regardless of provider. We move them to a shared section below both panels.
         See "Shared output settings" below. -->
  </div>

  <!-- Shared output settings (visible for both providers) -->
  <div class="card-body" id="sharedOutputSettings" style="padding-top: 0;">
    <div class="accordion-section" data-accordion="output">
      <button class="accordion-trigger" type="button">
        <svg class="accordion-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <polyline points="9 18 15 12 9 6"></polyline>
        </svg>
        <span class="accordion-title">Сохранение</span>
        <span class="accordion-summary" id="outputSummary"></span>
      </button>
      <div class="accordion-content">
        <div class="output-settings">
          <div class="form-group">
            <label class="form-label" for="outputPath">Путь для сохранения</label>
            <div style="display: flex; gap: 8px;">
              <input type="text" class="form-input" id="outputPath" placeholder="Выберите папку..." readonly>
              <button class="btn btn-secondary" id="selectOutputPathBtn">
                <svg class="icon" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path>
                </svg>
              </button>
            </div>
          </div>
          <div class="form-group" style="margin-top: 12px;">
            <label class="form-label" for="outputFileName">Имя файла</label>
            <input type="text" class="form-input" id="outputFileName" placeholder="merged_transcription" value="merged_transcription">
          </div>
        </div>
      </div>
    </div>
  </div>
</section>
```

**Important:** The outputPath and outputFileName fields are shared between providers.
They use the same DOM IDs as before (`outputPath`, `outputFileName`), so existing
save/restore logic continues to work. The Export accordion in Gemini settings should
be modified to only contain format/timecode options; the output path/filename moves
to this shared section.

**Step 2: Simplify launchBlock**

Replace the entire launchBlock with:

```html
<!-- Block 3: Launch -->
<section class="card" id="launchBlock">
  <div class="card-body" style="text-align: center; padding: 24px 32px;">
    <button class="btn btn-primary btn-large btn-glow" id="runPipelineBtn" disabled>
      <svg class="icon" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <polygon points="5 3 19 12 5 21 5 3"></polygon>
      </svg>
      Запустить конвейер
    </button>
    <p class="launch-hint" id="launchHint">Деление, расшифровка и объединение в один клик</p>
  </div>
</section>
```

**Step 3: Commit**

```bash
git add src/index.html
git commit -m "feat: add provider selector, local server panel, simplify launch block"
```

---

### Task 11: main.ts — provider switching logic

**Files:**
- Modify: `src/main.ts`

This is the largest frontend task. It involves:
1. Provider state management
2. Segmented control binding
3. Panel show/hide
4. Provider-aware API key management
5. Provider-aware pipeline launch
6. Provider-aware execution area

Due to the size, this task covers the core switching and API key logic. Execution area changes follow in the next task.

**Step 1: Add provider state to AppState**

In the `AppState` interface (around line 43), add:

```typescript
provider: 'gemini_cloud' | 'local_server';
hasStoredGeminiKey: boolean;
hasStoredLocalKey: boolean;
```

And update the initial state:

```typescript
provider: 'gemini_cloud',
hasStoredGeminiKey: false,
hasStoredLocalKey: false,
```

Remove the old `hasStoredApiKey` field and replace all references with `hasStoredGeminiKey`.

**Step 2: Add provider switching method**

```typescript
private switchProvider(provider: 'gemini_cloud' | 'local_server'): void {
  this.state.provider = provider;
  this.persist.updateSetting('provider', provider);

  // Update segmented control
  document.querySelectorAll('#providerSelector .segmented-control__btn').forEach((btn) => {
    btn.classList.toggle('active', (btn as HTMLElement).dataset.provider === provider);
  });

  // Show/hide panels
  const gemini = document.getElementById('geminiSettings')!;
  const local = document.getElementById('localSettings')!;
  gemini.style.display = provider === 'gemini_cloud' ? 'block' : 'none';
  local.style.display = provider === 'local_server' ? 'flex' : 'none';

  // Update launch hint
  const hint = document.getElementById('launchHint')!;
  hint.textContent = provider === 'gemini_cloud'
    ? 'Деление, расшифровка и объединение в один клик'
    : 'Отправка на сервер и расшифровка';

  this.updateLaunchButton();
}
```

**Step 3: Bind segmented control in init()**

Add to `init()`:

```typescript
this.bindProviderSelector();
```

Method:

```typescript
private bindProviderSelector(): void {
  document.querySelectorAll('#providerSelector .segmented-control__btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      const provider = (btn as HTMLElement).dataset.provider as 'gemini_cloud' | 'local_server';
      this.switchProvider(provider);
    });
  });
}
```

**Step 4: Update bindLaunchBlock()**

Replace the current `bindLaunchBlock()` to handle both providers' API keys:

```typescript
private bindLaunchBlock(): void {
  const runBtn = document.getElementById('runPipelineBtn') as HTMLButtonElement;
  runBtn.addEventListener('click', () => this.runPipeline());

  // Gemini key buttons
  document.getElementById('saveGeminiKeyBtn')!.addEventListener('click', () => this.saveProviderKey('gemini_cloud'));
  document.getElementById('removeGeminiKeyBtn')!.addEventListener('click', () => this.removeProviderKey('gemini_cloud'));

  // Local key buttons
  document.getElementById('saveLocalKeyBtn')!.addEventListener('click', () => this.saveProviderKey('local_server'));
  document.getElementById('removeLocalKeyBtn')!.addEventListener('click', () => this.removeProviderKey('local_server'));

  // Test connection
  document.getElementById('testConnectionBtn')!.addEventListener('click', () => this.testConnection());

  // Local server URL changes reset connection status
  document.getElementById('localServerUrl')!.addEventListener('input', () => {
    this.resetConnectionStatus();
    this.persist.updateSetting('localServerUrl', (document.getElementById('localServerUrl') as HTMLInputElement).value.trim(), 500);
  });

  // Local diarization
  document.getElementById('localSpeakerDiarization')!.addEventListener('change', () => {
    this.persist.updateSetting('localSpeakerDiarization',
      (document.getElementById('localSpeakerDiarization') as HTMLInputElement).checked);
  });

}
```

**Step 5: Provider-aware API key save/remove/check methods**

```typescript
private async saveProviderKey(provider: 'gemini_cloud' | 'local_server'): Promise<void> {
  const inputId = provider === 'gemini_cloud' ? 'geminiApiKeyInput' : 'localApiKeyInput';
  const statusId = provider === 'gemini_cloud' ? 'geminiKeyStatus' : 'localKeyStatus';
  const input = document.getElementById(inputId) as HTMLInputElement;
  const key = input.value.trim();

  if (!key) {
    this.showKeyStatus(statusId, 'Введите API ключ', 'warning');
    return;
  }

  try {
    await this.invoke('save_provider_api_key', { provider, apiKey: key });
    input.value = '';
    if (provider === 'gemini_cloud') {
      this.state.hasStoredGeminiKey = true;
    } else {
      this.state.hasStoredLocalKey = true;
      this.updateTestConnectionButton();
      this.resetConnectionStatus();
    }
    this.showKeyStatus(statusId, 'Ключ сохранён', 'success');
    this.updateLaunchButton();
  } catch (error) {
    this.showKeyStatus(statusId, 'Ошибка: ' + error, 'error');
  }
}

private async removeProviderKey(provider: 'gemini_cloud' | 'local_server'): Promise<void> {
  const statusId = provider === 'gemini_cloud' ? 'geminiKeyStatus' : 'localKeyStatus';
  try {
    await this.invoke('remove_provider_api_key', { provider });
    if (provider === 'gemini_cloud') {
      this.state.hasStoredGeminiKey = false;
    } else {
      this.state.hasStoredLocalKey = false;
      this.updateTestConnectionButton();
      this.resetConnectionStatus();
    }
    this.showKeyStatus(statusId, 'Ключ удалён', 'warning');
    this.updateLaunchButton();
  } catch (error) {
    this.showKeyStatus(statusId, 'Ошибка: ' + error, 'error');
  }
}

private async checkProviderKeys(): Promise<void> {
  try {
    const gemini = await this.invoke<{ stored: boolean; valid: boolean }>(
      'get_provider_api_key_status', { provider: 'gemini_cloud' }
    );
    this.state.hasStoredGeminiKey = gemini.stored;
    if (gemini.stored) {
      this.showKeyStatus('geminiKeyStatus', 'API ключ сохранён', 'success');
    }
  } catch (_) {}

  try {
    const local = await this.invoke<{ stored: boolean; valid: boolean }>(
      'get_provider_api_key_status', { provider: 'local_server' }
    );
    this.state.hasStoredLocalKey = local.stored;
    if (local.stored) {
      this.showKeyStatus('localKeyStatus', 'Ключ сохранён', 'success');
    }
    this.updateTestConnectionButton();
  } catch (_) {}

  this.updateLaunchButton();
}
```

Replace `await this.checkApiKey();` in `init()` with `await this.checkProviderKeys();`.

**Step 6: Update showKeyStatus helper (replaces showApiKeyStatus)**

```typescript
private showKeyStatus(elementId: string, message: string, variant: 'success' | 'warning' | 'error'): void {
  const el = document.getElementById(elementId)!;
  el.className = `status status-${variant}`;
  el.textContent = message;
  el.style.display = 'flex';

  // Auto-hide after 4 seconds for success/warning
  if (variant !== 'error') {
    setTimeout(() => { el.style.display = 'none'; }, 4000);
  }
}
```

**Step 7: Test connection methods**

```typescript
private async testConnection(): Promise<void> {
  const url = (document.getElementById('localServerUrl') as HTMLInputElement).value.trim();
  const statusEl = document.getElementById('connectionStatus')!;

  statusEl.className = 'connection-status status-idle';
  statusEl.textContent = 'Проверка...';

  try {
    const result = await this.invoke<ProviderHealth>('test_provider_connection', {
      provider: 'local_server',
      serverUrl: url || null,
    });

    statusEl.className = `connection-status status-${result.ok ? 'success' : 'error'}`;
    statusEl.textContent = result.message;
  } catch (error) {
    statusEl.className = 'connection-status status-error';
    statusEl.textContent = String(error);
  }
}

private resetConnectionStatus(): void {
  const el = document.getElementById('connectionStatus')!;
  el.className = 'connection-status status-idle';
  el.textContent = 'Не проверено';
}

private updateTestConnectionButton(): void {
  const btn = document.getElementById('testConnectionBtn') as HTMLButtonElement;
  btn.disabled = !this.state.hasStoredLocalKey;
}
```

**Step 8: Update updateLaunchButton()**

```typescript
private updateLaunchButton(): void {
  const btn = document.getElementById('runPipelineBtn') as HTMLButtonElement;
  const hasFile = !!this.state.selectedFile;

  if (this.state.provider === 'gemini_cloud') {
    btn.disabled = !hasFile || !this.state.hasStoredGeminiKey || this.state.isPipelineRunning;
  } else {
    const url = (document.getElementById('localServerUrl') as HTMLInputElement).value.trim();
    btn.disabled = !hasFile || !url || !this.state.hasStoredLocalKey || this.state.isPipelineRunning;
  }
}
```

**Step 9: Update loadSettings() to restore provider**

In `loadSettings()`, add:

```typescript
const provider = await this.persist.getSetting('provider');
this.state.provider = provider;
this.switchProvider(provider);

// Restore local server settings
const localUrl = await this.persist.getSetting('localServerUrl');
(document.getElementById('localServerUrl') as HTMLInputElement).value = localUrl;

const localDiarization = await this.persist.getSetting('localSpeakerDiarization');
(document.getElementById('localSpeakerDiarization') as HTMLInputElement).checked = localDiarization;
```

**Step 10: Update runPipeline() for provider dispatch**

At the beginning of `runPipeline()`, add the provider field to the request object and, for Local Server, override certain fields:

```typescript
const provider = this.state.provider;

// Output path and filename are shared between providers
let outputPath = (document.getElementById('outputPath') as HTMLInputElement).value.trim();
if (!outputPath && this.state.selectedFile) {
  outputPath = this.getParentFolder(this.state.selectedFile);
  (document.getElementById('outputPath') as HTMLInputElement).value = outputPath;
}
const fileName = (document.getElementById('outputFileName') as HTMLInputElement).value.trim() || 'merged_transcription';

if (provider === 'local_server') {
  const localUrl = (document.getElementById('localServerUrl') as HTMLInputElement).value.trim();
  const localDiarization = (document.getElementById('localSpeakerDiarization') as HTMLInputElement).checked;

  // Build request with provider-specific + shared fields
  // Gemini-specific fields use dummy defaults (ignored by backend for local_server)
  const request = {
    file_path: this.state.selectedFile,
    provider: 'local_server',
    local_server_url: localUrl,
    speaker_diarization: localDiarization,
    output_path: outputPath,
    file_name: fileName,
    // Gemini defaults (unused but required by FullPipelineRequest)
    max_duration: 1800,
    use_silence_detection: false,
    model: '',
    language: 'auto',
    include_timestamps: false,
    temperature: 0.0,
    diarization_mode: 'universal',
    output_format: 'txt',
    timecode_format: 'hms',
    include_extended_info: false,
  };
  // ... invoke with this request
}
```

For the Gemini path, add `provider: 'gemini_cloud'` to the existing request object and use the shared `outputPath`/`fileName` instead of reading them separately.

**Step 11: Commit**

```bash
git add src/main.ts
git commit -m "feat: add provider switching, local server API key management, test connection"
```

---

### Task 12: Execution area adaptation for Local Server

**Files:**
- Modify: `src/main.ts`
- Modify: `src/index.html`

**Step 1: Make execution stages dynamic**

The execution area HTML stays the same structurally (three exec-cards), but stage labels and IDs need to update when the provider is Local Server. Add a method:

```typescript
private setupExecutionArea(): void {
  const isLocal = this.state.provider === 'local_server';

  // Update exec card titles
  const titles = isLocal
    ? ['Отправка файла', 'Расшифровка', 'Сохранение']
    : ['Деление файла', 'Расшифровка', 'Объединение и экспорт'];

  const execCards = ['execSplitting', 'execTranscription', 'execMerging'];
  execCards.forEach((id, i) => {
    const title = document.querySelector(`#${id} .exec-title`);
    if (title) title.textContent = titles[i];
  });

  // Update footer labels
  const footerLabels = isLocal
    ? ['Отправка', 'Расшифровка', 'Сохранение']
    : ['Деление', 'Расшифровка', 'Экспорт'];

  const footerStages = ['footerSplitting', 'footerTranscription', 'footerMerging'];
  footerStages.forEach((id, i) => {
    const label = document.querySelector(`#${id} .footer-label`);
    if (label) label.textContent = footerLabels[i];
  });

  // Hide segment progress list and usage for local
  document.getElementById('segmentProgressList')!.style.display = isLocal ? 'none' : 'block';
  document.getElementById('transcriptionUsage')!.style.display = 'none';
  document.getElementById('finalUsageSummary')!.style.display = 'none';
}
```

Call `this.setupExecutionArea()` at the beginning of `runPipeline()`, right after showing execution area.

**Step 2: Map local server events to existing stage IDs**

In `listenForEvents()`, the `pipeline-stage` listener needs to map local stage names to the existing exec card IDs:

```typescript
private mapStageToExecId(stage: string): string {
  const stageMap: Record<string, PipelineStage> = {
    'splitting': 'splitting',
    'transcription': 'transcription',
    'merging': 'merging',
    // Local server stages map to the same 3 exec cards
    'uploading': 'splitting',
    'transcribing': 'transcription',
    'saving': 'merging',
  };
  return stageMap[stage] || stage;
}
```

Use this mapping in the `pipeline-stage` event handler to route local server events to the correct exec cards.

**Step 3: Commit**

```bash
git add src/main.ts src/index.html
git commit -m "feat: adapt execution area and footer for Local Server stages"
```

---

### Task 13: Automated Rust tests

**Files:**
- Create: `src-tauri/src/provider_tests.rs`
- Modify: `src-tauri/src/provider.rs` (add `#[cfg(test)] mod provider_tests;` or inline)

These tests cover the spec requirements from `phase12-integration-spec.md:514-520`.

**Step 1: Write tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    // --- Key separation ---

    #[test]
    fn provider_ids_have_distinct_keyring_accounts() {
        let gemini = ProviderId::GeminiCloud.keyring_account();
        let local = ProviderId::LocalServer.keyring_account();
        assert_ne!(gemini, local);
        assert_eq!(gemini, "gemini_api_key");
        assert_eq!(local, "local_server_api_key");
    }

    // --- URL normalization ---

    #[test]
    fn local_client_normalizes_trailing_slash() {
        let client = crate::local_server::LocalServerClient::new(
            "http://127.0.0.1:3470/", "test_key"
        );
        // base_url stored without trailing slash
        // We test indirectly via the health_check URL construction.
        // Direct field access requires pub(crate) — adjust visibility if needed.
        assert!(!client.base_url().ends_with('/'));
    }

    // --- Key validation ---

    #[test]
    fn gemini_key_validation_rejects_local_format() {
        let storage = crate::security::encryption::SecureStorage::new();
        // Local keys like "sl_abc12345_xxxx" should fail Gemini regex
        assert!(!storage.validate_provider_key_format(
            ProviderId::GeminiCloud,
            "sl_abc12345_xxxxxxxxxxxxxxxxxxxxxxxx"
        ));
    }

    #[test]
    fn local_key_validation_accepts_sl_prefix() {
        let storage = crate::security::encryption::SecureStorage::new();
        assert!(storage.validate_provider_key_format(
            ProviderId::LocalServer,
            "sl_abc12345_xxxxxxxxxxxxxxxxxxxxxxxx"
        ));
    }

    #[test]
    fn local_key_validation_rejects_empty() {
        let storage = crate::security::encryption::SecureStorage::new();
        assert!(!storage.validate_provider_key_format(
            ProviderId::LocalServer,
            ""
        ));
        assert!(!storage.validate_provider_key_format(
            ProviderId::LocalServer,
            "   "
        ));
    }

    // --- File name extension ---

    #[test]
    fn output_filename_no_double_extension() {
        let known_extensions = ["txt", "srt", "md"];
        let name = "report.txt";
        let has_known_ext = name
            .rsplit('.')
            .next()
            .map(|ext| known_extensions.contains(&ext))
            .unwrap_or(false);
        assert!(has_known_ext); // should NOT append .txt again

        let name2 = "report";
        let has_known_ext2 = name2
            .rsplit('.')
            .next()
            .map(|ext| known_extensions.contains(&ext))
            .unwrap_or(false);
        assert!(!has_known_ext2); // should append .txt
    }

    // --- ProviderId serde ---

    #[test]
    fn provider_id_serializes_as_snake_case() {
        let json = serde_json::to_string(&ProviderId::GeminiCloud).unwrap();
        assert_eq!(json, "\"gemini_cloud\"");
        let json = serde_json::to_string(&ProviderId::LocalServer).unwrap();
        assert_eq!(json, "\"local_server\"");
    }

    #[test]
    fn provider_id_deserializes_from_snake_case() {
        let p: ProviderId = serde_json::from_str("\"local_server\"").unwrap();
        assert_eq!(p, ProviderId::LocalServer);
    }
}
```

**Step 2: Add `base_url()` accessor to LocalServerClient**

In `local_server.rs`, add a public accessor needed by the test:

```rust
impl LocalServerClient {
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
    // ... existing methods
}
```

**Step 3: Run tests**

Run: `cd src-tauri && cargo test`
Expected: all tests pass.

**Step 4: Commit**

```bash
git add src-tauri/src/provider.rs src-tauri/src/provider_tests.rs src-tauri/src/local_server.rs
git commit -m "test: add unit tests for provider key separation, URL normalization, validation"
```

---

## Phase 5: Integration Testing

### Task 14: Manual integration test — Gemini path unchanged

**Steps:**
1. Run `cd src-tauri && cargo build`
2. Run `npm run tauri dev`
3. Verify Gemini Cloud tab is active by default
4. Verify all existing Gemini settings work as before
5. Verify API key save/remove works
6. If possible, run a small transcription to confirm Gemini path is unbroken

**Expected:** No regressions in existing Gemini flow.

### Task 15: Manual integration test — Local Server path

**Steps:**
1. Run `npm run tauri dev`
2. Switch to Local Server tab
3. Verify Gemini accordions disappear, local settings appear
4. Enter server URL, save API key — verify key status indicator
5. Verify Test Connection button disabled until key saved, then enabled
6. Click Test Connection — verify persistent status message
7. Change URL — verify status resets to "Not checked"
8. Select a file — verify output path/filename auto-populated
9. Verify launch button enables only when file + URL + saved key
10. If stenograf-locald is running, test full pipeline end-to-end

**Expected:** Local Server flow works end-to-end.

**Frontend gating checks** (from spec `phase12-integration-spec.md:524-528`):
- Switching to Local Server hides Gemini-only controls
- `serverUrl` persists between sessions (check localStorage)
- Local API key NOT in localStorage (verify with devtools)
- Launch button disabled without URL + key in local mode
- Test Connection shows meaningful result

### Task 16: Final cleanup and verify

**Steps:**
1. Run `cd src-tauri && cargo test` — all tests pass
2. Run `cd src-tauri && cargo clippy` — no warnings
3. Verify no console errors in dev mode
4. Switch between providers multiple times — settings preserved
5. Restart app — provider choice and settings restored

```bash
git add -A
git commit -m "feat: complete Local Server provider integration (Phase 12)"
```

---

## Design decisions (resolved during review)

### Stage ID model

Backend emits provider-specific stage names (`uploading`, `transcribing`, `saving` for Local;
`splitting`, `transcription`, `merging` for Gemini). Frontend maps all stage names to 3 physical
exec-card slots using `setupExecutionArea()` which relabels titles/footer based on provider,
and `mapStageToExecId()` which routes events.

The mapping is:
- `uploading` → exec card #1 (same slot as `splitting`)
- `transcribing` → exec card #2 (same slot as `transcription`)
- `saving` → exec card #3 (same slot as `merging`)

This means the HTML has 3 fixed exec-cards and 3 fixed footer dots. Their labels change
dynamically. The `PipelineStage` type is a union of both provider stage sets. The
`setStageStatus()` method accepts the mapped ID (always one of `splitting | transcription | merging`
as DOM IDs), while event data carries the provider-native stage name.

### Output path/filename

Shared between providers. Single set of DOM elements (`outputPath`, `outputFileName`).
Extracted from Gemini's Export accordion into a shared "Сохранение" section visible for both.

---

## Summary

| Phase | Tasks | Focus |
|-------|-------|-------|
| 1 | Tasks 1-3 | Backend: types + secure storage |
| 2 | Tasks 4-6 | Backend: HTTP client + pipeline |
| 3 | Tasks 7-8 | Frontend: types + settings |
| 4 | Tasks 9-12 | Frontend: UI components |
| 5 | Tasks 13-16 | Tests + integration testing |

**Total: 16 tasks across 5 phases.**
