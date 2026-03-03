# Session 2: Core Bug Fixes

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Fix all functional bugs: broken timestamp regex, silent error swallowing in transcription, dead progress bars, API key flow mismatch, and broken pipeline restore.

**Architecture:** Each bug fix is independent. Timestamp regex fix is the most complex (regex rewrite + parse function update). Error handling fix requires both Rust struct changes and frontend status update. Progress bar fix is a pure frontend ID rename. API key flow fix touches both frontend and backend.

**Tech Stack:** Rust (backend), TypeScript (frontend), HTML

**Prerequisite:** Session 1 (Security Hardening) should be completed first.

---

### Task 1: Fix timestamp regex to match `HH:MM:SS.mmm` format

**Files:**
- Modify: `src-tauri/src/commands.rs:480-494` (regex patterns)
- Modify: `src-tauri/src/commands.rs:620-643` (parse_timecode_to_seconds)

**Context:** The pipeline's `format_timestamp` (orchestrator.rs:727) produces `HH:MM:SS.mmm` (e.g., `00:01:23.456`). But all three regexes in `process_transcription_content` use `\d{1,2}:\d{2}(?::\d{2})?` which cannot match `.mmm` after seconds. And `parse_timecode_to_seconds` parses seconds as `u32` which fails on `"23.456"`.

**Step 1: Move regex compilation outside the loop and fix patterns**

Find lines 466-494 in `process_transcription_content`. The three regexes are compiled inside the `for line in content.lines()` loop. Move them before the loop and add milliseconds support.

The timestamp capture group needs to change from:
```
(\d{1,2}:\d{2}(?::\d{2})?|\d+)
```
to:
```
(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)
```

This adds `(?:\.\d{1,3})?` after seconds and after bare-number seconds.

Replace lines 466-494 with:

```rust
    // Compile regexes ONCE before the loop (not per-line)
    let re_complex = Regex::new(
        r"^\[(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)\]\s*\[([^\]]+)\]\s*(?:\[([^\]]+)\]\s*)?(.*)$",
    ).map_err(|e| format!("Regex error: {}", e))?;

    let re_with_file = Regex::new(
        r"^\[(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)\]\s*\[([^\]]+)\]\s*(.*)$",
    ).map_err(|e| format!("Regex error: {}", e))?;

    let re_simple = Regex::new(
        r"^\[(\d{1,2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?|\d+(?:\.\d{1,3})?)\]\s*(.*)$",
    ).map_err(|e| format!("Regex error: {}", e))?;

    for line in content.lines() {
```

**Step 2: Fix `parse_timecode_to_seconds` to handle fractional seconds**

Change return type from `u32` to `f64` and parse fractional parts. Replace the entire function (lines 620-643):

```rust
fn parse_timecode_to_seconds(timecode: &str) -> Result<f64, String> {
    let parts: Vec<&str> = timecode.split(':').collect();

    match parts.len() {
        2 => {
            // MM:SS or MM:SS.mmm
            let minutes: f64 = parts[0].parse().map_err(|_| "Invalid minutes")?;
            let seconds: f64 = parts[1].parse().map_err(|_| "Invalid seconds")?;
            Ok(minutes * 60.0 + seconds)
        }
        3 => {
            // HH:MM:SS or HH:MM:SS.mmm
            let hours: f64 = parts[0].parse().map_err(|_| "Invalid hours")?;
            let minutes: f64 = parts[1].parse().map_err(|_| "Invalid minutes")?;
            let seconds: f64 = parts[2].parse().map_err(|_| "Invalid seconds")?;
            Ok(hours * 3600.0 + minutes * 60.0 + seconds)
        }
        1 => {
            // Just seconds, possibly with decimal (e.g., "330" or "330.5")
            let seconds: f64 = parts[0].parse().map_err(|_| "Invalid seconds")?;
            Ok(seconds)
        }
        _ => Err(format!("Unsupported timecode format: {}", timecode)),
    }
}
```

**Step 3: Update `convert_timecode` to use f64 and preserve milliseconds**

Replace the `convert_timecode` function (lines 564-618):

```rust
fn convert_timecode(
    timecode: &str,
    target_format: &str,
    custom_format: Option<&str>,
) -> Result<String, String> {
    let total_seconds = parse_timecode_to_seconds(timecode)?;
    let total_millis = (total_seconds * 1000.0).round() as i64;
    let hours = total_millis / 3_600_000;
    let minutes = (total_millis % 3_600_000) / 60_000;
    let secs = (total_millis % 60_000) / 1000;
    let millis = total_millis % 1000;

    match target_format {
        "hms" => {
            Ok(format!("{:02}:{:02}:{:02}", hours, minutes, secs))
        }
        "hms_ms" => {
            Ok(format!("{:02}:{:02}:{:02}.{:03}", hours, minutes, secs, millis))
        }
        "seconds" => {
            Ok(format!("{}", total_millis / 1000))
        }
        "seconds_ms" => {
            Ok(format!("{:.3}", total_seconds))
        }
        "custom" => {
            if let Some(custom_fmt) = custom_format {
                let result = custom_fmt
                    .replace("HH", &format!("{:02}", hours))
                    .replace("MM", &format!("{:02}", minutes))
                    .replace("SS", &format!("{:02}", secs))
                    .replace("MS", &format!("{:03}", millis));
                Ok(result)
            } else {
                Err("Custom format specified but no format provided".to_string())
            }
        }
        _ => {
            Ok(timecode.to_string())
        }
    }
}
```

**Step 4: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 5: Commit**

```bash
git add src-tauri/src/commands.rs
git commit -m "fix: support HH:MM:SS.mmm timestamps in regex and timecode conversion

The pipeline generates timestamps with milliseconds (HH:MM:SS.mmm) but
the export regexes only matched HH:MM:SS without decimals. Also moved
regex compilation outside the per-line loop for performance."
```

---

### Task 2: Fix silent error swallowing in `transcribe_segments`

**Files:**
- Modify: `src-tauri/src/commands.rs:676-681` (TranscribeSegmentsResponse struct)
- Modify: `src-tauri/src/commands.rs:806-850` (error handling)
- Modify: `src/main.ts:1356` (frontend completion handler)

**Step 1: Add failure tracking to `TranscribeSegmentsResponse`**

Find the struct around line 676:
```rust
pub struct TranscribeSegmentsResponse {
    pub success: bool,
    pub transcriptions: Vec<TranscriptionResult>,
    pub message: String,
}
```

Replace with:
```rust
pub struct TranscribeSegmentsResponse {
    pub success: bool,
    pub transcriptions: Vec<TranscriptionResult>,
    pub message: String,
    pub failed_segments: Vec<FailedSegment>,
    pub total_segments: usize,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FailedSegment {
    pub index: usize,
    pub error: String,
}
```

**Step 2: Track failures in the transcription loop**

Find lines 806-850. Before the loop, add a `failed_segments` vec. In the `Err` branch, push instead of just println:

Add before the loop (around line 790):
```rust
let mut failed_segments: Vec<FailedSegment> = Vec::new();
let total_segments = request.segments.len();
```

Replace the `Err` branch (lines 829-832):
```rust
Err(e) => {
    let error_msg = format!("Failed to transcribe segment {}: {}", index, e);
    log::warn!("{}", error_msg);
    failed_segments.push(FailedSegment {
        index,
        error: e.to_string(),
    });
}
```

Replace the return (lines 845-850):
```rust
let transcriptions_count = transcriptions.len();
let has_failures = !failed_segments.is_empty();
let message = if has_failures {
    format!(
        "Transcribed {} of {} segments ({} failed)",
        transcriptions_count, total_segments, failed_segments.len()
    )
} else {
    format!("Successfully transcribed {} segments", transcriptions_count)
};

Ok(TranscribeSegmentsResponse {
    success: !has_failures,
    transcriptions,
    message,
    failed_segments,
    total_segments,
})
```

**Step 3: Update frontend to handle partial failures**

Find around line 1356 in `src/main.ts` where the transcription result is processed. After receiving the result, check `success` and `failed_segments`:

After the successful invoke, add:
```typescript
if (!result.success) {
  const failedCount = result.failed_segments?.length || 0;
  const totalCount = result.total_segments || 0;
  this.showError(
    `Транскрибирование частично завершено: ${failedCount} из ${totalCount} сегментов не удалось обработать`
  );
}
```

Also update the TypeScript types in `src/types/index.ts` — add to the response interface:
```typescript
export interface TranscribeSegmentsResponse {
  success: boolean;
  transcriptions: TranscriptionResult[];
  message: string;
  failed_segments?: Array<{ index: number; error: string }>;
  total_segments?: number;
}
```

**Step 4: Verify it compiles**

Run: `cd src-tauri && cargo check` and `npx tsc --noEmit`

**Step 5: Commit**

```bash
git add src-tauri/src/commands.rs src/main.ts src/types/index.ts
git commit -m "fix: report failed segments instead of silently swallowing errors

transcribe_segments now tracks which segments failed and returns
failed_segments[] with error details. success is false when any
segment fails. Frontend displays warning for partial failures."
```

---

### Task 3: Fix progress bar element ID mismatch

**Files:**
- Modify: `src/main.ts:359-370` (updateProgress function)

**Context:** `updateProgress` writes to `progressFill`/`progressText` which don't exist in index.html. The actual IDs are `splittingProgressFill`/`splittingProgressText` for step 2 and `transcribeProgressFill`/`transcribeProgressText` for step 3.

**Step 1: Rewrite updateProgress to target correct elements**

Find `updateProgress` around line 359:

```typescript
private updateProgress(progress: number, message: string) {
  const progressFill = document.getElementById('progressFill');
  const progressText = document.getElementById('progressText');
  // ...
}
```

Replace with logic that updates the correct progress bar based on the current pipeline stage:

```typescript
private updateProgress(progress: number, message: string) {
  // Update splitting progress bar (Step 2)
  const splittingFill = document.getElementById('splittingProgressFill');
  const splittingText = document.getElementById('splittingProgressText');
  // Update transcription progress bar (Step 3)
  const transcribeFill = document.getElementById('transcribeProgressFill');
  const transcribeText = document.getElementById('transcribeProgressText');

  // Determine which progress bar to update based on message content or state
  if (message.includes('транскриб') || message.includes('Transcrib')) {
    if (transcribeFill) (transcribeFill as HTMLElement).style.width = `${Math.min(100, progress)}%`;
    if (transcribeText) transcribeText.textContent = message;
  } else {
    if (splittingFill) (splittingFill as HTMLElement).style.width = `${Math.min(100, progress)}%`;
    if (splittingText) splittingText.textContent = message;
  }
}
```

**Step 2: Verify the progress elements exist in HTML**

Check `src/index.html` for these IDs:
- Line ~180: `id="splittingProgressFill"` and `id="splittingProgressText"`
- Line ~284: `id="transcribeProgressFill"` and `id="transcribeProgressText"`

**Step 3: Commit**

```bash
git add src/main.ts
git commit -m "fix: update progress bars with correct element IDs

updateProgress was targeting progressFill/progressText which don't
exist in the HTML. Now targets splittingProgressFill and
transcribeProgressFill based on the operation type."
```

---

### Task 4: Fix API key flow — wire remove button and check stored key on startup

**Files:**
- Modify: `src/main.ts:150-199` (initializeEventListeners — add removeApiKeyBtn handler)
- Modify: `src/main.ts:1255-1262` (checkTranscriptionReadiness — check backend)

**Step 1: Wire the removeApiKeyBtn handler**

Find in `initializeEventListeners` around line 160 where `saveApiKeyBtn` is fetched. After the `saveApiKeyBtn.addEventListener(...)` line, add:

```typescript
const removeApiKeyBtn = document.getElementById('removeApiKeyBtn');
if (removeApiKeyBtn) {
  removeApiKeyBtn.addEventListener('click', this.removeApiKey.bind(this));
}
```

Then add a new method to the class:

```typescript
private async removeApiKey() {
  try {
    await this.invoke('remove_api_key');
    const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
    apiKeyInput.value = '';
    this.showApiKeyStatus('API ключ удалён', 'success');
    this.state.hasStoredApiKey = false;
    this.checkTranscriptionReadiness();
  } catch (error) {
    this.showApiKeyStatus(`Ошибка удаления: ${error}`, 'error');
  }
}
```

**Step 2: Check stored key on startup**

In the constructor or initialization logic, after the app is set up, add a call to check if a key is already stored:

```typescript
private async checkStoredApiKey() {
  try {
    const status = await this.invoke<{ stored: boolean; valid: boolean }>('get_api_key_status');
    this.state.hasStoredApiKey = status.stored;
    if (status.stored) {
      this.showApiKeyStatus('API ключ сохранён', 'success');
    }
    this.checkTranscriptionReadiness();
  } catch (error) {
    // Ignore — key not stored
  }
}
```

Call this from the initialization flow (e.g., right after `new TranscriptionAssistant(...)` or in the constructor).

**Step 3: Update `checkTranscriptionReadiness` to use stored key status**

Find around line 1255:
```typescript
private checkTranscriptionReadiness() {
  const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
  const hasApiKey = apiKeyInput.value.trim().length > 0;
```

Replace with:
```typescript
private checkTranscriptionReadiness() {
  const apiKeyInput = document.getElementById('apiKeyInput') as HTMLInputElement;
  const hasApiKey = apiKeyInput.value.trim().length > 0 || this.state.hasStoredApiKey;
```

Also add `hasStoredApiKey: boolean` to the state type/initialization (default `false`).

**Step 4: Update `runFullPipeline` validation similarly**

Find around line 1524:
```typescript
if (!apiKeyInput.value.trim()) {
  this.showError('Введите API ключ для транскрибирования');
  return;
}
```

Replace with:
```typescript
if (!apiKeyInput.value.trim() && !this.state.hasStoredApiKey) {
  this.showError('Введите и сохраните API ключ для транскрибирования');
  return;
}
```

**Step 5: Commit**

```bash
git add src/main.ts
git commit -m "fix: wire remove API key button and check stored key on startup

The remove button in HTML was not connected to any handler. Also,
transcription readiness now checks backend stored key status, not
just the input field value. Fixes issue where saved key was ignored
after app restart."
```

---

### Task 5: Fix pipeline restore directory mismatch

**Files:**
- Modify: `src-tauri/src/commands.rs:1001-1030` (restore_pipeline_state)

**Context:** `start_audio_processing` creates `{name}_segments/` (audio.rs:80). But `restore_pipeline_state` looks for `{name}_transcription/` (commands.rs:1022). They will never find each other.

**Step 1: Update restore to check both directory patterns**

Find `restore_pipeline_state` around line 1001. After the `work_dir` computation (line 1022), add a check for both naming patterns:

```rust
// Check for both directory naming conventions
let work_dir_transcription = parent_dir.join(format!("{}_transcription", file_name));
let work_dir_segments = parent_dir.join(format!("{}_segments", file_name));

let work_dir = if work_dir_transcription.exists() {
    work_dir_transcription
} else if work_dir_segments.exists() {
    work_dir_segments
} else {
    return Ok(PipelineStatusResponse {
        has_previous_state: false,
        ..Default::default()
    });
};
```

Also update the segment scan logic to look for audio files directly in the `_segments` directory (flat structure), not just in a `chunks/` subdirectory.

**Step 2: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 3: Commit**

```bash
git add src-tauri/src/commands.rs
git commit -m "fix: restore_pipeline_state checks both _segments and _transcription dirs

start_audio_processing creates {name}_segments/ but restore looked
only for {name}_transcription/. Now checks both patterns."
```

---

### Task 6: Fix UTF-8 byte-boundary panics on Russian text

**Files:**
- Modify: `src-tauri/src/gemini/transcription.rs:93-101` (ContextManager::update_context)
- Modify: `src-tauri/src/commands.rs:895-899` (preview truncation)

**Step 1: Fix `update_context` string slicing**

Find around line 93 in transcription.rs:
```rust
if new_context.len() > self.max_context_length {
    let start = new_context.len() - self.max_context_length;
    self.previous_context = Some(new_context[start..].to_string());
```

Replace with:
```rust
if new_context.len() > self.max_context_length {
    // Find a safe char boundary to avoid panicking on multi-byte chars
    let target_start = new_context.len() - self.max_context_length;
    let start = new_context.ceil_char_boundary(target_start);
    self.previous_context = Some(new_context[start..].to_string());
```

Note: `ceil_char_boundary` is available since Rust 1.73 (stable). If on an older Rust, use:
```rust
let mut start = new_context.len() - self.max_context_length;
while !new_context.is_char_boundary(start) {
    start += 1;
}
self.previous_context = Some(new_context[start..].to_string());
```

**Step 2: Fix preview truncation in commands.rs**

Find around line 895:
```rust
let truncated_preview = if preview.len() > 2000 {
    format!("{}...", &preview[..2000])
```

Replace with:
```rust
let truncated_preview = if preview.len() > 2000 {
    let mut end = 2000;
    while !preview.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &preview[..end])
```

**Step 3: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 4: Commit**

```bash
git add src-tauri/src/gemini/transcription.rs src-tauri/src/commands.rs
git commit -m "fix: use safe char boundaries when slicing UTF-8 strings

Slicing at raw byte offsets panics on multi-byte characters (Cyrillic
text is 2 bytes per char). Now finds the nearest char boundary."
```

---

## Verification Checklist

After all tasks:
1. `cd src-tauri && cargo check` — Rust compiles
2. `npx tsc --noEmit` — TypeScript compiles
3. `npm run tauri:dev` — App starts
4. Test: split a file → verify splitting progress bar updates live
5. Test: transcription with intentionally wrong API key → verify error is shown, not silent success
6. Test: export transcription → verify timecodes in output match selected format
7. Test: close app and reopen → verify "restore" finds previous segments
8. Test: API key saved → close/reopen → transcribe button should be enabled
