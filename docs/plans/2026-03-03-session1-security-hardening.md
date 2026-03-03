# Session 1: Security Hardening

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Eliminate all exploitable security vulnerabilities — XSS injection chain, overly permissive Tauri config, API key exposure, and command injection.

**Architecture:** Defense-in-depth: tighten CSP to block inline scripts, sanitize all innerHTML with an escapeHtml utility, restrict fs-scope to minimum needed directories, move API key from URL to header. Each fix is independent and can be committed separately.

**Tech Stack:** TypeScript (frontend), Rust (backend), Tauri 1.5 config (JSON)

---

### Task 1: Add `escapeHtml` utility function

**Files:**
- Create: `src/utils/escapeHtml.ts`

**Step 1: Create the utility**

```typescript
// src/utils/escapeHtml.ts
export function escapeHtml(str: string): string {
  return str
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#039;');
}
```

**Step 2: Commit**

```bash
git add src/utils/escapeHtml.ts
git commit -m "feat: add escapeHtml utility for XSS prevention"
```

---

### Task 2: Fix XSS in `onSplittingComplete` (2 innerHTML sites)

**Files:**
- Modify: `src/main.ts:440-490`

**Step 1: Add import at the top of main.ts**

At the top of `src/main.ts` (among existing imports), add:
```typescript
import { escapeHtml } from './utils/escapeHtml';
```

**Step 2: Fix innerHTML at line ~447 (outputFolder in title + text)**

Find the `folderDiv.innerHTML` assignment around line 440-456. Escape `outputFolder` in both the `title` attribute and the text node output of `truncatePath`:

Before:
```typescript
<div class="folder-path" title="${outputFolder}">${this.truncatePath(outputFolder)}</div>
```

After:
```typescript
<div class="folder-path" title="${escapeHtml(outputFolder)}">${escapeHtml(this.truncatePath(outputFolder))}</div>
```

**Step 3: Fix innerHTML at lines ~482-486 (filename, duration)**

Find the `segmentItem.innerHTML` assignment around line 482-488. Escape `filename` and `segment.duration`:

Before:
```typescript
<div class="segment-name">${filename}</div>
<div class="segment-duration">${segment.duration || 'неизвестно'}</div>
```

After:
```typescript
<div class="segment-name">${escapeHtml(filename)}</div>
<div class="segment-duration">${escapeHtml(segment.duration || 'неизвестно')}</div>
```

**Step 4: Verify the app compiles**

Run: `cd src-tauri && cargo check` (for Rust) and `npx tsc --noEmit` (for TS)

**Step 5: Commit**

```bash
git add src/main.ts
git commit -m "fix(security): escape HTML in onSplittingComplete to prevent XSS"
```

---

### Task 3: Fix XSS in `updateMergeResults` (filePath, message)

**Files:**
- Modify: `src/main.ts:863-873`

**Step 1: Escape all dynamic values in the innerHTML**

Find `infoContainer.innerHTML` around line 863. Escape `filePath`, `truncatedPath`, and `message`:

Before:
```typescript
<span class="result-value" title="${filePath}">${truncatedPath}</span>
...
${message ? `<div class="result-message">${message}</div>` : ''}
```

After:
```typescript
<span class="result-value" title="${escapeHtml(filePath)}">${escapeHtml(truncatedPath)}</span>
...
${message ? `<div class="result-message">${escapeHtml(message)}</div>` : ''}
```

**Step 2: Commit**

```bash
git add src/main.ts
git commit -m "fix(security): escape HTML in updateMergeResults to prevent XSS"
```

---

### Task 4: Fix XSS in `populateSegmentsList` (filename, duration)

**Files:**
- Modify: `src/main.ts:1193-1202`

**Step 1: Escape dynamic values**

Find `segmentDiv.innerHTML` around line 1193. Escape `filename` and `duration`:

Before:
```typescript
<div class="segment-name">${filename}</div>
<div class="segment-duration">${duration}</div>
```

After:
```typescript
<div class="segment-name">${escapeHtml(filename)}</div>
<div class="segment-duration">${escapeHtml(duration)}</div>
```

**Step 2: Commit**

```bash
git add src/main.ts
git commit -m "fix(security): escape HTML in populateSegmentsList"
```

---

### Task 5: Fix XSS in `populateAvailableTranscriptions` (entry.name)

**Files:**
- Modify: `src/main.ts:1421-1427`

**Step 1: Escape entry.name**

Find `fileDiv.innerHTML` around line 1421. Escape `entry.name`:

Before:
```typescript
<div class="transcription-name">${entry.name}</div>
```

After:
```typescript
<div class="transcription-name">${escapeHtml(entry.name)}</div>
```

**Step 2: Commit**

```bash
git add src/main.ts
git commit -m "fix(security): escape HTML in populateAvailableTranscriptions"
```

---

### Task 6: Fix XSS in `showPreviewModal` (previewText) — highest risk

**Files:**
- Modify: `src/main.ts:1483-1496`

**Step 1: Switch previewText from innerHTML to textContent**

The `<pre>` tag contains raw transcription text that can include arbitrary HTML. Fix by building the modal structure first, then assigning previewText via textContent.

Find `modal.innerHTML` around line 1483. Replace `<pre>${previewText}</pre>` with `<pre class="preview-content"></pre>`, then after the innerHTML assignment, set the text safely:

Before:
```typescript
modal.innerHTML = `
  <div class="modal-content">
    ...
    <div class="modal-body">
      <pre>${previewText}</pre>
    </div>
    ...
  </div>
`;
```

After:
```typescript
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
```

Also replace the inline `onclick` handler with an event listener (needed to remove CSP `unsafe-inline` dependency later):
```typescript
const closeBtn = modal.querySelector('.modal-close-btn') as HTMLButtonElement;
closeBtn.addEventListener('click', () => modal.remove());
const closeX = modal.querySelector('.modal-close') as HTMLButtonElement;
closeX.addEventListener('click', () => modal.remove());
```

**Step 2: Commit**

```bash
git add src/main.ts
git commit -m "fix(security): use textContent for preview modal to prevent XSS"
```

---

### Task 7: Remove `window.app = app` global exposure

**Files:**
- Modify: `src/main.ts:69`

**Step 1: Guard behind dev-only check or remove entirely**

Find line 69:
```typescript
(window as any).app = app;
```

Replace with:
```typescript
if (import.meta.env.DEV) {
  (window as unknown as { app: TranscriptionAssistant }).app = app;
}
```

Or remove entirely if no debugging is needed. The DEV guard ensures it's stripped in production builds by Vite.

**Step 2: Commit**

```bash
git add src/main.ts
git commit -m "fix(security): guard window.app exposure behind DEV mode"
```

---

### Task 8: Tighten CSP — remove `unsafe-eval`

**Files:**
- Modify: `src-tauri/tauri.conf.json:76`

**Step 1: Remove unsafe-eval from CSP**

Find line 76:
```json
"csp": "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline' 'unsafe-eval'"
```

Replace with:
```json
"csp": "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'"
```

Note: `unsafe-inline` for scripts is also removed. Vite's production build bundles all JS into hashed files — no inline scripts needed. If the preview modal had inline `onclick` handlers, Task 6 already converted those to event listeners.

**Step 2: Test locally**

Run: `npm run tauri:dev` and verify the app loads and basic functions work (file selection, button clicks, modal opening).

**Step 3: Commit**

```bash
git add src-tauri/tauri.conf.json
git commit -m "fix(security): remove unsafe-eval and unsafe-inline from CSP"
```

---

### Task 9: Restrict fs-scope — remove `$HOME` and excessive directories

**Files:**
- Modify: `src-tauri/tauri.conf.json:23-26`

**Step 1: Remove $HOME, $PUBLIC, $PICTURE, $DESKTOP from scope**

The app only needs:
- `$APPDATA`, `$APPLOCALDATA`, `$APPCONFIG`, `$APPLOG` — app data storage
- `$DOCUMENT`, `$DOWNLOAD` — where users keep media files

Find lines 23-26:
```json
"fs": {
  "all": true,
  "scope": ["$APPDATA", "$APPLOCALDATA", "$APPCONFIG", "$APPLOG", "$DOCUMENT", "$DOWNLOAD", "$PICTURE", "$PUBLIC", "$DESKTOP", "$HOME"]
}
```

Replace with:
```json
"fs": {
  "all": true,
  "scope": ["$APPDATA", "$APPLOCALDATA", "$APPCONFIG", "$APPLOG", "$DOCUMENT", "$DOWNLOAD"]
}
```

**Step 2: Test that file selection and transcription export still work**

Run `npm run tauri:dev`, select a file from Documents or Downloads, verify the workflow.

**Step 3: Commit**

```bash
git add src-tauri/tauri.conf.json
git commit -m "fix(security): restrict fs-scope to minimum required directories"
```

---

### Task 10: Move API key from URL query parameter to HTTP header

**Files:**
- Modify: `src-tauri/src/gemini/client.rs:72-77, 118-123`

**Step 1: Fix `test_connection` method (lines 72-77)**

Find:
```rust
let url = format!(
    "{}/{}?key={}",
    self.base_url,
    self.model.endpoint(),
    self.api_key
);

let response = self.client.post(&url).json(&test_request).send().await?;
```

Replace with:
```rust
let url = format!(
    "{}/{}",
    self.base_url,
    self.model.endpoint()
);

let response = self.client
    .post(&url)
    .header("x-goog-api-key", &self.api_key)
    .json(&test_request)
    .send()
    .await?;
```

**Step 2: Fix `transcribe_audio` method (lines 118-125)**

Find the same pattern:
```rust
let url = format!(
    "{}/{}?key={}",
    self.base_url,
    self.model.endpoint(),
    self.api_key
);

let response = self.client.post(&url).json(&gemini_request).send().await?;
```

Replace with:
```rust
let url = format!(
    "{}/{}",
    self.base_url,
    self.model.endpoint()
);

let response = self.client
    .post(&url)
    .header("x-goog-api-key", &self.api_key)
    .json(&gemini_request)
    .send()
    .await?;
```

**Step 3: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 4: Commit**

```bash
git add src-tauri/src/gemini/client.rs
git commit -m "fix(security): move API key from URL query to x-goog-api-key header"
```

---

### Task 11: Fix command injection in `open_folder`

**Files:**
- Modify: `src-tauri/src/commands.rs:429-458`

**Step 1: Add path validation before executing shell open**

Find the `open_folder` function around line 429. Add validation that the path is an existing directory before calling the OS open command:

Before (conceptual — the function just calls `cmd /c start` with raw path):
```rust
#[tauri::command]
pub async fn open_folder(path: String) -> Result<(), String> {
    // ... directly passes path to shell
```

Add at the start of the function:
```rust
let p = std::path::Path::new(&path);
if !p.exists() {
    return Err("Path does not exist".to_string());
}
if !p.is_dir() {
    return Err("Path is not a directory".to_string());
}
```

This ensures only existing directories can be opened, preventing execution of arbitrary commands.

**Step 2: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 3: Commit**

```bash
git add src-tauri/src/commands.rs
git commit -m "fix(security): validate path is existing directory in open_folder"
```

---

### Task 12: Fix double backslash escaping in frontend `openSegmentsFolder`

**Files:**
- Modify: `src/main.ts:727-730`

**Step 1: Remove manual backslash escaping**

Find around line 727:
```typescript
const fixedPath = folderPath.replace(/\\/g, '\\\\');
await this.invoke('open_folder', { path: fixedPath });
```

Replace with:
```typescript
await this.invoke('open_folder', { path: folderPath });
```

Tauri's `invoke` already handles JSON serialization correctly.

**Step 2: Commit**

```bash
git add src/main.ts
git commit -m "fix: remove double backslash escaping before IPC invoke"
```

---

## Verification Checklist

After all tasks:
1. `cd src-tauri && cargo check` — Rust compiles
2. `npx tsc --noEmit` — TypeScript compiles
3. `npm run tauri:dev` — App starts, basic workflow works
4. Verify CSP in DevTools (F12 → Console) — no CSP violations for normal operation
5. Test file selection from Documents and Downloads folders
6. Test transcription preview modal with text containing `<script>` and `&` characters
