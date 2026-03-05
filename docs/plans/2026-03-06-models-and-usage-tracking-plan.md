# Models Update & API Usage Tracking — Implementation Plan

**Goal:** Replace deprecated Gemini models with current ones (2.5 stable + 3.x preview), add custom model support in UI, and show live + final token usage with approximate cost.

**Design doc:** `docs/plans/2026-03-05-models-and-usage-tracking-design.md`

---

## ALREADY DONE — DO NOT REDO

`src-tauri/src/gemini/models.rs` is fully updated:
- GeminiModel enum has 6 variants + Custom(String)
- ModelPricing struct, pricing() method
- UsageSummary struct
- endpoint(), display_name(), max_output_tokens(), is_free_tier(), get_limits()
- from_id() with legacy migrations
- All tests pass

---

## HOW TO USE THIS PLAN

1. Read the tasks below in order (Task 1 → Task 6).
2. For each task, run its **"Skip if done"** check first. If the check passes, skip to the next task.
3. If the check fails, implement the task, run its verification, commit, and move to the next.
4. After all tasks are done, output `<promise>ALL TASKS COMPLETE</promise>`.

---

### Task 1: Fix model resolution in commands.rs and orchestrator.rs [x]

The code currently does not compile because `commands.rs` and `orchestrator.rs` reference deleted enum variants (`GeminiModel::Flash20`, `GeminiModel::Flash20_8B`).

**Skip if done:** `cd src-tauri && cargo check 2>&1 | grep -c "error"` returns `0`.

**Files:**
- `src-tauri/src/commands.rs`
- `src-tauri/src/pipeline/orchestrator.rs`

**What to do:**

1. In `commands.rs`, find the model match block (around line 788):
```rust
let model = match request.model.as_str() {
    "gemini-2.5-flash" => GeminiModel::Flash25,
    "gemini-2.0-flash" => GeminiModel::Flash20,
    "gemini-2.0-flash-8b" => GeminiModel::Flash20_8B,
    other if other.starts_with("models/") => GeminiModel::Custom(other.to_string()),
    _ => GeminiModel::Flash25,
};
```
Replace it with:
```rust
let model = GeminiModel::from_id(request.model.as_str());
```

2. In `orchestrator.rs`, find `fn resolve_model` (around line 684):
```rust
fn resolve_model(model_id: &str) -> GeminiModel {
    match model_id {
        "gemini-2.5-flash" => GeminiModel::Flash25,
        "gemini-2.0-flash" => GeminiModel::Flash20,
        "gemini-2.0-flash-8b" => GeminiModel::Flash20_8B,
        ...
    }
}
```
Replace the entire body with:
```rust
fn resolve_model(model_id: &str) -> GeminiModel {
    GeminiModel::from_id(model_id)
}
```

3. In `transcription.rs`, find any hardcoded `max_output_tokens: 16_384` and replace with `model.max_output_tokens()`. If the model isn't accessible at that scope, keep the hardcoded value for now.

**Verify:** `cd src-tauri && cargo check && cargo test`

**Commit:** `git add src-tauri/src/commands.rs src-tauri/src/pipeline/orchestrator.rs src-tauri/src/gemini/transcription.rs && git commit -m "refactor: use GeminiModel::from_id() in commands.rs and orchestrator.rs"`

---

### Task 2: Wire UsageSummary through response structs and transcription loop [x]

**Skip if done:** `grep -c "usage_summary" src-tauri/src/commands.rs` returns a number > 0.

**Files:**
- `src-tauri/src/commands.rs`

**What to do:**

1. Add `tokens_used: u32` field to `TranscriptionResult` struct (around line 721).

2. Add `usage_summary: Option<UsageSummary>` to `TranscribeSegmentsResponse` (around line 712) and `FullPipelineResponse` (around line 761). Import `UsageSummary` from `crate::gemini::models`.

3. Add `UsageUpdateEvent` struct:
```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageUpdateEvent {
    pub total_tokens: u32,
    pub estimated_cost_usd: f64,
    pub chunks_completed: usize,
    pub chunks_total: usize,
}
```

4. In `transcribe_segments` function, before the segment loop, add accumulators:
```rust
let mut total_prompt_tokens: u32 = 0;
let mut total_completion_tokens: u32 = 0;
```

5. After each successful `engine.process_chunk` (around line 894), capture tokens and emit event:
```rust
// After Ok(result):
let estimated_completion = (result.text.len() as u32) / 4;
let estimated_prompt = result.tokens_used.saturating_sub(estimated_completion);
total_prompt_tokens += estimated_prompt;
total_completion_tokens += estimated_completion;
```
Add `tokens_used: result.tokens_used` when constructing `TranscriptionResult` (around line 914).

6. After accumulating tokens, emit a usage update event:
```rust
let _ = window.emit(
    "transcription-usage-update",
    UsageUpdateEvent {
        total_tokens: total_prompt_tokens + total_completion_tokens,
        estimated_cost_usd: {
            let pricing = model.pricing();
            let input_rate = pricing.input_audio_per_m.unwrap_or(pricing.input_text_per_m);
            (total_prompt_tokens as f64 / 1_000_000.0) * input_rate
                + (total_completion_tokens as f64 / 1_000_000.0) * pricing.output_per_m
        },
        chunks_completed: transcriptions.len(),
        chunks_total: total_segments,
    },
);
```

7. At the end of the function, before returning, compute the final usage summary:
```rust
let usage_summary = {
    let total = total_prompt_tokens + total_completion_tokens;
    let pricing = model.pricing();
    let input_rate = pricing.input_audio_per_m.unwrap_or(pricing.input_text_per_m);
    let cost = (total_prompt_tokens as f64 / 1_000_000.0) * input_rate
             + (total_completion_tokens as f64 / 1_000_000.0) * pricing.output_per_m;
    Some(UsageSummary {
        prompt_tokens: total_prompt_tokens,
        completion_tokens: total_completion_tokens,
        total_tokens: total,
        estimated_cost_usd: cost,
    })
};
```
Include `usage_summary` in the returned `TranscribeSegmentsResponse`.

8. Fix all struct construction sites that now require the new fields (`tokens_used`, `usage_summary`). For `FullPipelineResponse`, set `usage_summary: None` for now (pipeline path gets its own tracking in Task 3).

**Verify:** `cd src-tauri && cargo check && cargo test`

**Commit:** `git add src-tauri/src/commands.rs && git commit -m "feat: wire UsageSummary and live usage events through transcription loop"`

---

### Task 3: Add usage tracking to pipeline orchestrator [x]

**Skip if done:** `grep -c "usage_summary\|UsageUpdateEvent\|transcription-usage-update" src-tauri/src/pipeline/orchestrator.rs` returns a number > 0.

**Files:**
- `src-tauri/src/pipeline/orchestrator.rs`

**What to do:**

The orchestrator already has `transcription.tokens_used` available (around line 451). Add token accumulation and event emission similar to Task 2:

1. Add token accumulators before the transcription chunk loop.
2. After each successful chunk, accumulate tokens and emit `transcription-usage-update` via the event channel.
3. At the end, include usage_summary in the response if the orchestrator builds `FullPipelineResponse`.

Note: The orchestrator uses `PipelineEvent` enum and an `event_tx` channel. You may need to either:
- Add a new `PipelineEvent::UsageUpdate { ... }` variant, or
- Emit the Tauri event directly if a `Window` handle is available, or
- Pass usage data back through the return value.

Check how the orchestrator currently communicates with the frontend and follow the same pattern.

**Verify:** `cd src-tauri && cargo check && cargo test`

**Commit:** `git add src-tauri/src/pipeline/orchestrator.rs && git commit -m "feat: add usage tracking to pipeline orchestrator"`

---

### Task 4: Update frontend HTML — model selector and usage display [x]

**Skip if done:** `grep -c "optgroup" src/index.html` returns a number > 0.

**Files:**
- `src/index.html`
- `src/style.css` (note: the file is `style.css`, NOT `styles.css`)

**What to do:**

1. In `src/index.html`, replace the `<select id="transcribeModelSelect">` and its options (lines ~129-133):
```html
<select class="form-input" id="transcribeModelSelect">
  <optgroup label="Stable">
    <option value="gemini-2.5-flash-lite">Gemini 2.5 Flash Lite</option>
    <option value="gemini-2.5-flash" selected>Gemini 2.5 Flash (рекомендуется)</option>
    <option value="gemini-2.5-pro">Gemini 2.5 Pro</option>
  </optgroup>
  <optgroup label="Preview">
    <option value="gemini-3.1-flash-lite-preview">Gemini 3.1 Flash Lite (Preview)</option>
    <option value="gemini-3-flash-preview">Gemini 3 Flash (Preview)</option>
    <option value="gemini-3.1-pro-preview">Gemini 3.1 Pro (Preview)</option>
  </optgroup>
  <option value="custom">Custom model...</option>
</select>
<input type="text" class="form-input" id="customModelInput" placeholder="Введите model ID (например gemini-2.5-flash)" style="display: none; margin-top: 8px;">
```

2. After the transcription progress text (after `<p class="progress-text" id="transcribeProgressText">`, around line 285), add:
```html
<div id="transcriptionUsage" class="usage-display" style="display: none;">
  <span id="usageTokens"></span> | <span id="usageCost"></span>
</div>
```

3. After the transcription results div (`id="transcribeResults"`, around line 288), add:
```html
<div id="finalUsageSummary" class="usage-summary" style="display: none;"></div>
```

4. In `src/style.css`, add at the end:
```css
.usage-display {
    font-size: 0.85em;
    color: var(--text-secondary, #888);
    margin-top: 4px;
    font-variant-numeric: tabular-nums;
}

.usage-summary {
    font-size: 0.85em;
    color: var(--text-secondary, #888);
    margin-top: 8px;
    padding: 8px 12px;
    background: var(--bg-secondary, #f5f5f5);
    border-radius: 6px;
    font-variant-numeric: tabular-nums;
}
```

**Verify:** Open `src/index.html` and visually confirm the model selector HTML has optgroups and the usage display divs exist.

**Commit:** `git add src/index.html src/style.css && git commit -m "feat: update model selector with optgroups and add usage display areas"`

---

### Task 5: Update frontend TypeScript — model logic, usage events, settings migration [x]

**Skip if done:** `grep -c "transcription-usage-update" src/main.ts` returns a number > 0.

**Files:**
- `src/main.ts`
- `src/services/PersistService.ts`

**What to do:**

1. **PersistService.ts** — In `getSettings()` (around line 89), add model migration after retrieving stored settings:
```typescript
async getSettings(): Promise<PipelineSettings> {
    const stored = this.getStoredSettings();
    if (!stored) return DEFAULT_SETTINGS;

    // Migrate deprecated model IDs
    const MODEL_MIGRATIONS: Record<string, string> = {
        'gemini-2.0-flash': 'gemini-2.5-flash',
        'gemini-2.0-flash-8b': 'gemini-2.5-flash-lite',
        'gemini-2.0-flash-lite': 'gemini-2.5-flash-lite',
        'gemini-1.5-flash': 'gemini-2.5-flash',
    };
    if (stored.model && MODEL_MIGRATIONS[stored.model]) {
        stored.model = MODEL_MIGRATIONS[stored.model];
        this.saveSettings(stored);
    }

    return stored;
}
```

2. **main.ts** — Update `getModelShortLabel` (around line 391):
```typescript
private getModelShortLabel(modelId: string): string {
    const map: Record<string, string> = {
        'gemini-2.5-flash-lite': 'Flash Lite 2.5',
        'gemini-2.5-flash': 'Flash 2.5',
        'gemini-2.5-pro': 'Pro 2.5',
        'gemini-3.1-flash-lite-preview': 'Flash Lite 3.1',
        'gemini-3-flash-preview': 'Flash 3',
        'gemini-3.1-pro-preview': 'Pro 3.1',
    };
    return map[modelId] || modelId;
}
```

3. **main.ts** — Add custom model input toggle. In `bindSettingsWatchers` (or nearby), add:
```typescript
const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
const customInput = document.getElementById('customModelInput') as HTMLInputElement;

modelSelect.addEventListener('change', () => {
    const isCustom = modelSelect.value === 'custom';
    customInput.style.display = isCustom ? 'block' : 'none';
    if (!isCustom) {
        this.persist.updateSetting('model', modelSelect.value, 500);
    }
});

customInput.addEventListener('input', () => {
    if (customInput.value.trim()) {
        this.persist.updateSetting('model', customInput.value.trim(), 500);
    }
});
```

4. **main.ts** — When loading settings, handle custom model select value:
```typescript
// In loadSettings() where model select value is set:
const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
const customInput = document.getElementById('customModelInput') as HTMLInputElement;
const optionExists = Array.from(modelSelect.options).some(o => o.value === s.model);
if (optionExists) {
    modelSelect.value = s.model;
    customInput.style.display = 'none';
} else {
    modelSelect.value = 'custom';
    customInput.value = s.model;
    customInput.style.display = 'block';
}
```

5. **main.ts** — When collecting settings to send to backend, use custom input value if custom is selected:
Find where `model` is read from the select (around line 503 and 616). Update to:
```typescript
const modelSelect = document.getElementById('transcribeModelSelect') as HTMLSelectElement;
const customInput = document.getElementById('customModelInput') as HTMLInputElement;
const model = modelSelect.value === 'custom' ? customInput.value.trim() : modelSelect.value;
```

6. **main.ts** — Listen for usage update events. Add near the `transcription-segment-progress` listener:
```typescript
interface UsageUpdateEvent {
    totalTokens: number;
    estimatedCostUsd: number;
    chunksCompleted: number;
    chunksTotal: number;
}

this.unlisteners.push(await this.listen<UsageUpdateEvent>(
    'transcription-usage-update',
    (event) => {
        const { totalTokens, estimatedCostUsd } = event.payload;
        const usageEl = document.getElementById('transcriptionUsage')!;
        usageEl.style.display = 'block';
        document.getElementById('usageTokens')!.textContent =
            `Токены: ${totalTokens.toLocaleString()}`;
        document.getElementById('usageCost')!.textContent =
            `~$${estimatedCostUsd.toFixed(4)}`;
    },
));
```

7. **main.ts** — Display final usage summary after receiving transcription response:
```typescript
if (response.usage_summary) {
    const u = response.usage_summary;
    const el = document.getElementById('finalUsageSummary')!;
    el.style.display = 'block';
    el.textContent = `Токены: ${u.total_tokens.toLocaleString()} (prompt: ${u.prompt_tokens.toLocaleString()} / completion: ${u.completion_tokens.toLocaleString()}) | ~$${u.estimated_cost_usd.toFixed(4)}`;
}
```

8. **main.ts** — Reset usage display when starting a new transcription:
```typescript
document.getElementById('transcriptionUsage')!.style.display = 'none';
document.getElementById('finalUsageSummary')!.style.display = 'none';
```

**Verify:** `npx tsc --noEmit` (or however the project checks TS types)

**Commit:** `git add src/main.ts src/services/PersistService.ts && git commit -m "feat: frontend usage display, custom model input, settings migration"`

---

### Task 6: Final verification and build [x]

**Skip if done:** `cd src-tauri && cargo build 2>&1 | grep -c "error"` returns `0` AND all the checks below pass.

**Steps:**

1. `cd src-tauri && cargo test` — all tests must pass.
2. `cd src-tauri && cargo build` — must compile without errors.
3. Check TypeScript compilation if build script exists (try `npm run build` or `npx tsc --noEmit` in project root).
4. If any step fails, fix the issue and re-run.

**Commit (only if fixes were needed):** `git add -A && git commit -m "fix: address issues found in final verification"`

After all checks pass, output:

```
<promise>ALL TASKS COMPLETE</promise>
```
