# Frontend Redesign Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Restructure the UI for natural top-to-bottom flow: file input -> settings -> launch -> execution results, with a sticky progress footer and per-segment transcription feedback.

**Architecture:** Remove step-by-step mode entirely. Keep only the full pipeline flow (`run_full_transcription_pipeline`). Add distinct Tauri events for stage transitions and per-segment transcription progress. Merge `PipelineControl.ts` functionality into the main app class and remove it. New HTML/CSS/TS for accordion settings, execution blocks, and animated sticky footer.

**Tech Stack:** TypeScript, HTML5, CSS3 (animations/keyframes), Tauri 1.5 (Rust backend for event emission)

**Security note:** All dynamic content rendered to DOM uses `escapeHtml()` from `src/utils/escapeHtml.ts`. Static SVG icons in template literals contain no user data.

---

### Task 1: Backend -- Add distinct pipeline events

**Files:**
- Modify: `src-tauri/src/commands.rs:28` (add structs after ProcessingProgress)
- Modify: `src-tauri/src/commands.rs:804-880` (transcribe_segments loop)
- Modify: `src-tauri/src/commands.rs:1192-1293` (run_full_transcription_pipeline)

The backend already emits generic `processing-progress` events. We need distinct events so the frontend can cleanly update execution blocks and the sticky footer.

**Step 1: Add new event structs**

Add after `ProcessingProgress` struct (~line 28) in `src-tauri/src/commands.rs`:

```rust
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PipelineStageEvent {
    pub stage: String,
    pub status: String, // "started" | "completed" | "error"
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TranscriptionSegmentEvent {
    pub index: usize,
    pub total: usize,
    pub status: String, // "started" | "completed" | "error"
    pub text_length: usize,
    pub segment_name: String,
}
```

**Step 2: Add per-segment events in `transcribe_segments`**

In the `for (index, segment)` loop (~line 804):

Before `match engine.process_chunk(...)` (line 834), add:
```rust
let segment_name = PathBuf::from(&segment.path)
    .file_name()
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| format!("segment_{}", index + 1));

let _ = window.emit(
    "transcription-segment-progress",
    TranscriptionSegmentEvent {
        index,
        total: total_segments,
        status: "started".to_string(),
        text_length: 0,
        segment_name: segment_name.clone(),
    },
);
```

After the successful `transcriptions.push(...)` (inside `Ok(()) =>` block, ~line 858), add:
```rust
let _ = window.emit(
    "transcription-segment-progress",
    TranscriptionSegmentEvent {
        index,
        total: total_segments,
        status: "completed".to_string(),
        text_length: result_text_len,
        segment_name: segment_name.clone(),
    },
);
```

Note: capture `result.text.len()` before the move. Add `let result_text_len = result.text.len();` before the `write_result` block.

After the error `failed_segments.push(...)` (~line 878), add:
```rust
let _ = window.emit(
    "transcription-segment-progress",
    TranscriptionSegmentEvent {
        index,
        total: total_segments,
        status: "error".to_string(),
        text_length: 0,
        segment_name: segment_name.clone(),
    },
);
```

**Step 3: Add stage events in `run_full_transcription_pipeline`**

Add stage start/complete events around each major operation:

Before `start_audio_processing` call (~line 1222):
```rust
let _ = window.emit("pipeline-stage", PipelineStageEvent {
    stage: "splitting".to_string(),
    status: "started".to_string(),
    message: "Разделение аудио на сегменты...".to_string(),
});
```

After `start_audio_processing` returns successfully:
```rust
let _ = window.emit("pipeline-stage", PipelineStageEvent {
    stage: "splitting".to_string(),
    status: "completed".to_string(),
    message: format!("Создано {} сегментов", audio_result.segments.len()),
});
```

Before `transcribe_segments` call:
```rust
let _ = window.emit("pipeline-stage", PipelineStageEvent {
    stage: "transcription".to_string(),
    status: "started".to_string(),
    message: format!("Транскрибирование {} сегментов...", audio_result.segments.len()),
});
```

After `transcribe_segments` returns:
```rust
let _ = window.emit("pipeline-stage", PipelineStageEvent {
    stage: "transcription".to_string(),
    status: "completed".to_string(),
    message: format!("Транскрибировано {} сегментов", transcription_result.transcriptions.len()),
});
```

Before merge/export:
```rust
let _ = window.emit("pipeline-stage", PipelineStageEvent {
    stage: "merging".to_string(),
    status: "started".to_string(),
    message: "Объединение и экспорт...".to_string(),
});
```

After export succeeds:
```rust
let _ = window.emit("pipeline-stage", PipelineStageEvent {
    stage: "merging".to_string(),
    status: "completed".to_string(),
    message: format!("Сохранено: {}", final_output),
});
```

**Step 4: Verify it compiles**

Run: `cd src-tauri && cargo check`
Expected: SUCCESS

**Step 5: Run existing tests**

Run: `cd src-tauri && cargo test`
Expected: All 70 tests pass (events are fire-and-forget, no test changes needed)

**Step 6: Commit**

```bash
git add src-tauri/src/commands.rs
git commit -m "feat: add distinct pipeline-stage and transcription-segment-progress events"
```

---

### Task 2: New HTML structure

**Files:**
- Rewrite: `src/index.html`

The new structure: header, file block, settings accordion, launch block, execution area (hidden), sticky footer (hidden).

**Step 1: Write new `src/index.html`**

See design doc for full structure. Key sections:
- `#fileBlock` -- drop zone + file info + clear button
- `#settingsBlock` -- 3 accordion sections (splitting, transcription, export)
- `#launchBlock` -- grid with start button (left) and API key (right)
- `#executionArea` (display:none) -- 3 exec cards: splitting, transcription, merging
- `#pipelineFooter` (fixed bottom, hidden via transform) -- 3 dots + 2 connectors

Important element IDs that must match TypeScript:
- File: `fileDropZone`, `dropIcon`, `loadingSpinner`, `dropText`, `selectFileBtn`, `fileInfo`, `fileName`, `fileDuration`, `fileSize`, `ffmpegStatus`, `ffmpegDownloadProgress`, `ffmpegProgressFill`, `ffmpegProgressText`, `ffmpegReady`, `clearStateBtn`
- Settings: `maxDuration`, `silenceDetection`, `transcribeModelSelect`, `transcribeLanguageSelect`, `transcribeLanguageInput`, `includeTimestamps`, `speakerDiarization`, `mergeOutputFormat`, `mergeTimecodeFormat`, `includeExtendedInfo`, `outputPath`, `selectOutputPathBtn`, `outputFileName`
- Summaries: `splitSummary`, `transcribeSummary`, `exportSummary`
- Launch: `runPipelineBtn`, `apiKeyInput`, `saveApiKeyBtn`, `removeApiKeyBtn`, `apiKeyStatus`
- Execution: `executionArea`, `execSplitting`, `execTranscription`, `execMerging`, `splitProgressFill`, `splitProgressText`, `splitResults`, `transcribeProgressFill`, `transcribeProgressText`, `segmentProgressList`, `transcribeResults`, `mergeProgressFill`, `mergeProgressText`, `mergeResults`
- Footer: `pipelineFooter`, `footerSplitting`, `footerTranscription`, `footerMerging`, `connectorSplitTranscribe`, `connectorTranscribeMerge`

Full HTML content is specified in the design doc `2026-03-04-frontend-redesign-design.md`. The implementing engineer should write the complete HTML file following the structure above.

**Step 2: Verify frontend builds**

Run: `npm run build 2>&1 | head -20`
Expected: Build succeeds

**Step 3: Commit**

```bash
git add src/index.html
git commit -m "feat: new HTML structure for frontend redesign"
```

---

### Task 3: New CSS -- accordion, execution blocks, sticky footer, animations

**Files:**
- Modify: `src/style.css`

**Step 1: Remove old step-specific CSS**

Remove these rules (no longer needed since step-by-step mode is removed):
- `.pipeline-master-control`, `.pipeline-master-control::before`
- `.pipeline-master-hint`
- `.pipeline-workspace`
- `.pipeline-step`, `.step-active`, `.step-completed`, `.step-error`, `.step-disabled`
- `.step-header`, `.step-number` and all `.pipeline-step.step-* .step-number` variants
- `.step-title`, `.step-title h2`, `.step-description`
- `.step-status`, `.step-content`
- `.step-actions`, `.step-actions .btn`
- `.btn-large` (will be re-added with new definition)

Keep: `:root`, `body`, `.container`, `header`, all form controls, all button base styles, all progress bar styles, status indicator/petal animation styles, drop zone, file info, status messages, responsive base rules, `.btn-glow`.

**Step 2: Add card component styles**

Add `.card`, `.card-header`, `.card-header h2`, `.card-body` styles. Card uses `background: var(--bg-card)`, rounded corners 20px, `backdrop-filter: blur(10px)`, margin-bottom 24px.

**Step 3: Add accordion styles**

Add `.accordion-section`, `.accordion-trigger`, `.accordion-icon`, `.accordion-title`, `.accordion-summary`, `.accordion-content` styles. Content uses `max-height: 0` / `max-height: 600px` transition for open/close. Icon rotates 90deg when open.

**Step 4: Add launch layout styles**

Add `.launch-layout` (2-column grid), `.launch-start`, `.launch-hint`, `.launch-apikey`, `.api-input-group`, `.btn-large`, `.btn-small`. Responsive: single column on mobile.

**Step 5: Add execution block styles**

Add `.exec-card` (with colored left border transitions), `.exec-header`, `.exec-title`, `.exec-status-icon`, `.exec-body`, `.exec-results`. States: `.exec-active` (blue border), `.exec-completed` (green border), `.exec-error` (red border).

**Step 6: Add segment progress list styles**

Add `.segment-progress-list`, `.segment-progress-item`, `.seg-icon`, `.seg-name`, `.seg-status`, and color variants `.seg-completed`, `.seg-active`, `.seg-error`.

**Step 7: Add sticky footer styles and animations**

Add `.pipeline-footer` (fixed bottom, transform translateY(100%) by default, `.visible` shows it). Add `.footer-stages`, `.footer-stage`, `.footer-dot`, `.footer-label`, `.footer-connector`. States: `.stage-active` (blue pulsing dot with `@keyframes footerPulse`), `.stage-completed` (green dot), `.stage-error` (red dot). Connector `.filled` fills green via `::after` width transition. Add `body.footer-active` padding-bottom.

**Step 8: Verify build**

Run: `npm run build 2>&1 | head -20`
Expected: BUILD SUCCESS

**Step 9: Commit**

```bash
git add src/style.css
git commit -m "feat: CSS for accordion, execution blocks, sticky footer with animations"
```

---

### Task 4: TypeScript -- Core app rewrite

**Files:**
- Rewrite: `src/main.ts`
- Remove: `src/components/PipelineControl.ts`

The new `main.ts` contains a single `App` class with these responsibilities:
- File selection and drag-drop
- Accordion toggle and summary updates
- Settings load/save via PersistService
- API key management (merged from PipelineControl/ApiKeyManager)
- Pipeline launch (single `run_full_transcription_pipeline` call)
- Event listeners for `pipeline-stage`, `transcription-segment-progress`, `processing-progress`, `ffmpeg-download-progress`
- Execution block state management
- Sticky footer state management
- Per-segment progress rendering

**Step 1: Write new `main.ts`**

Key structure:
```
App class:
  state: AppState (selectedFile, stages, segments, transcriptions, segmentStatuses)

  init() -> loadSettings, bindAll, checkApiKey, listenEvents

  // File Block
  bindFileBlock(), selectFile(), handleFileSelected(), showFileLoading(), clearState()

  // Accordion
  bindAccordion(), updateAccordionSummaries()

  // Settings
  bindSettingsWatchers(), loadSettings(), saveCurrentSettings()

  // Launch
  bindLaunchBlock(), checkApiKey(), saveApiKey(), removeApiKey(), updateLaunchButton()

  // Pipeline
  runPipeline(), onPipelineComplete()

  // Events
  listenForEvents() -> pipeline-stage, transcription-segment-progress, processing-progress, ffmpeg-download-progress

  // Stage Management
  setStageStatus() -> updates exec block + footer

  // Segment Progress
  updateSegmentProgress(), renderSegmentList()

  // Footer
  showFooter(), updateFooter()

  // Utilities
  selectOutputPath(), getParentFolder()
```

Critical behavior:
- `runPipeline()` calls `invoke('run_full_transcription_pipeline', { request: {...} })`
- Stage events drive execution block and footer state changes
- Segment events drive the per-segment progress list in transcription exec block
- `processing-progress` events drive the splitting progress bar
- `onPipelineComplete()` renders final results in merge exec block
- All user-provided strings rendered to DOM go through `escapeHtml()`
- DOM elements created via `document.createElement()` where possible; `textContent` for text-only content; `escapeHtml()` for any dynamic content in template strings

**Step 2: Delete PipelineControl.ts**

```bash
rm src/components/PipelineControl.ts
```

The PipelineControl functionality (start pipeline, listen for pipeline-event, show progress) is now handled by the App class directly.

**Step 3: Verify ApiKeyManager.ts is unused**

The new main.ts handles API keys directly. `ApiKeyManager.ts` is no longer imported. Leave the file in place but do not import it.

**Step 4: Verify build**

Run: `npm run build 2>&1 | head -30`
Expected: BUILD SUCCESS

**Step 5: Commit**

```bash
git add src/main.ts
git rm src/components/PipelineControl.ts
git commit -m "feat: rewrite main.ts for new layout, remove PipelineControl"
```

---

### Task 5: Split results display in execution block

**Files:**
- Modify: `src/main.ts` (onPipelineComplete method)

When the pipeline completes, show the list of created segments in the splitting execution block.

**Step 1: Add split results rendering**

In `onPipelineComplete()`, after setting `this.state.segments`, render segment list into `#splitResults` using `document.createElement()` for each segment item. Each item shows segment filename and duration. Use `escapeHtml()` on segment name and duration values. Set `splitResults.style.display = 'block'`.

**Step 2: Verify build**

Run: `npm run build 2>&1 | head -10`
Expected: BUILD SUCCESS

**Step 3: Commit**

```bash
git add src/main.ts
git commit -m "feat: render split results in execution block"
```

---

### Task 6: Backend tests for new event structs

**Files:**
- Modify: `src-tauri/src/commands.rs` (add `#[cfg(test)]` block)

**Step 1: Write serialization tests**

```rust
#[cfg(test)]
mod event_tests {
    use super::*;

    #[test]
    fn pipeline_stage_event_serializes() {
        let event = PipelineStageEvent {
            stage: "splitting".to_string(),
            status: "started".to_string(),
            message: "Test".to_string(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("splitting"));
        assert!(json.contains("started"));
    }

    #[test]
    fn transcription_segment_event_serializes() {
        let event = TranscriptionSegmentEvent {
            index: 0,
            total: 3,
            status: "completed".to_string(),
            text_length: 1500,
            segment_name: "seg_001.mp3".to_string(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"index\":0"));
        assert!(json.contains("\"total\":3"));
        assert!(json.contains("seg_001.mp3"));
    }
}
```

**Step 2: Run tests**

Run: `cd src-tauri && cargo test event_tests -- --nocapture`
Expected: 2 tests PASS

**Step 3: Run all tests**

Run: `cd src-tauri && cargo test`
Expected: All tests pass (72 total)

**Step 4: Commit**

```bash
git add src-tauri/src/commands.rs
git commit -m "test: add serialization tests for new pipeline event structs"
```

---

### Task 7: Final cleanup and verification

**Files:**
- Verify all files compile and build

**Step 1: Check for unused imports**

Ensure `main.ts` does not import `PipelineControl` or `ApiKeyManager`. Ensure `ModelSelector` is not imported if not used.

**Step 2: Full frontend build**

Run: `npm run build`
Expected: BUILD SUCCESS with no errors

**Step 3: Full backend build and tests**

Run: `cd src-tauri && cargo test`
Expected: All tests pass

**Step 4: TypeScript type check**

Run: `npx tsc --noEmit 2>&1 | head -20`
Expected: No new errors

**Step 5: Commit**

```bash
git add -A
git commit -m "chore: cleanup unused imports and verify build"
```

---

## Summary of Changes

| File | Action | Description |
|------|--------|-------------|
| `src-tauri/src/commands.rs` | Modify | Add `PipelineStageEvent`, `TranscriptionSegmentEvent` structs; emit events in `transcribe_segments` and `run_full_transcription_pipeline`; add serialization tests |
| `src/index.html` | Rewrite | New layout: file -> settings accordion -> launch -> execution blocks -> sticky footer |
| `src/style.css` | Modify | Remove step styles; add card, accordion, launch, execution block, sticky footer + animation CSS |
| `src/main.ts` | Rewrite | New `App` class with accordion, pipeline execution, segment progress, footer management |
| `src/components/PipelineControl.ts` | Remove | Functionality merged into main App class |
