# Models Update & API Usage Tracking — Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Replace deprecated Gemini models with current ones (2.5 stable + 3.x preview), add custom model support in UI, and show live + final token usage with approximate cost.

**Architecture:** Update GeminiModel enum with 6 models + pricing metadata, wire UsageSummary through Tauri events and response structs, display live cost under progress bar and final cost in summary.

**Tech Stack:** Rust (Tauri backend), TypeScript (frontend), Tauri events for live updates.

**Design doc:** `docs/plans/2026-03-05-models-and-usage-tracking-design.md`

---

### Task 1: Update GeminiModel enum and pricing metadata

**Files:**
- Modify: `src-tauri/src/gemini/models.rs`

**Step 1: Replace enum variants and add pricing**

Replace the current `GeminiModel` enum and its impls with:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GeminiModel {
    Flash25Lite,     // gemini-2.5-flash-lite
    Flash25,         // gemini-2.5-flash (default)
    Pro25,           // gemini-2.5-pro
    Flash31Lite,     // gemini-3.1-flash-lite-preview
    Flash3,          // gemini-3-flash-preview
    Pro31,           // gemini-3.1-pro-preview
    Custom(String),  // User-specified model ID
}
```

Add a `ModelPricing` struct:

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPricing {
    /// Cost per 1M input tokens (text)
    pub input_text_per_m: f64,
    /// Cost per 1M input tokens (audio); None means use text rate (approximate)
    pub input_audio_per_m: Option<f64>,
    /// Cost per 1M output tokens
    pub output_per_m: f64,
}
```

Update `endpoint()`:

```rust
impl GeminiModel {
    pub fn endpoint(&self) -> String {
        let model_id = match self {
            Self::Flash25Lite => "gemini-2.5-flash-lite",
            Self::Flash25 => "gemini-2.5-flash",
            Self::Pro25 => "gemini-2.5-pro",
            Self::Flash31Lite => "gemini-3.1-flash-lite-preview",
            Self::Flash3 => "gemini-3-flash-preview",
            Self::Pro31 => "gemini-3.1-pro-preview",
            Self::Custom(id) => id.as_str(),
        };
        format!("models/{}:generateContent", model_id)
    }
}
```

Note: `endpoint()` return type changes from `&str` to `String`. Update callers in `client.rs` accordingly (the format! in `transcribe_audio` and `test_connection` already takes `&str` via `.endpoint()` — just ensure it compiles with `String`).

Update `display_name()`:

```rust
pub fn display_name(&self) -> &str {
    match self {
        Self::Flash25Lite => "Gemini 2.5 Flash Lite",
        Self::Flash25 => "Gemini 2.5 Flash",
        Self::Pro25 => "Gemini 2.5 Pro",
        Self::Flash31Lite => "Gemini 3.1 Flash Lite (Preview)",
        Self::Flash3 => "Gemini 3 Flash (Preview)",
        Self::Pro31 => "Gemini 3.1 Pro (Preview)",
        Self::Custom(_) => "Custom Model",
    }
}
```

Add `pricing()`:

```rust
pub fn pricing(&self) -> ModelPricing {
    match self {
        Self::Flash25Lite => ModelPricing {
            input_text_per_m: 0.10,
            input_audio_per_m: Some(0.30),
            output_per_m: 0.40,
        },
        Self::Flash25 => ModelPricing {
            input_text_per_m: 0.30,
            input_audio_per_m: Some(1.00),
            output_per_m: 2.50,
        },
        Self::Pro25 => ModelPricing {
            input_text_per_m: 1.25,
            input_audio_per_m: None, // approximate: use text rate
            output_per_m: 10.00,
        },
        Self::Flash31Lite => ModelPricing {
            input_text_per_m: 0.25,
            input_audio_per_m: Some(0.50),
            output_per_m: 1.50,
        },
        Self::Flash3 => ModelPricing {
            input_text_per_m: 0.50,
            input_audio_per_m: Some(1.00),
            output_per_m: 3.00,
        },
        Self::Pro31 => ModelPricing {
            input_text_per_m: 2.00,
            input_audio_per_m: None, // approximate: use text rate
            output_per_m: 12.00,
        },
        Self::Custom(_) => ModelPricing {
            input_text_per_m: 0.0,
            input_audio_per_m: None,
            output_per_m: 0.0,
        },
    }
}
```

Update `max_output_tokens()` — add new method:

```rust
pub fn max_output_tokens(&self) -> u32 {
    match self {
        Self::Custom(_) => 8_192,
        _ => 65_536, // All 2.5+ and 3.x models support 65K output
    }
}
```

Update `is_free_tier()`:

```rust
pub fn is_free_tier(&self) -> bool {
    matches!(self, Self::Flash25Lite | Self::Flash25 | Self::Pro25 | Self::Flash31Lite | Self::Flash3)
    // Pro31 has NO free tier
}
```

Update `get_limits()` to use reasonable defaults for all models (the exact RPM/TPM are not published by Google, so use conservative estimates):

```rust
pub fn get_limits(&self) -> ModelLimits {
    match self {
        Self::Custom(_) => ModelLimits::default(),
        Self::Pro25 | Self::Pro31 => ModelLimits {
            requests_per_minute: 150,
            tokens_per_minute: 2_000_000,
            requests_per_day: u32::MAX,
        },
        _ => ModelLimits {  // All flash models
            requests_per_minute: 1000,
            tokens_per_minute: 4_000_000,
            requests_per_day: u32::MAX,
        },
    }
}
```

**Step 2: Update tests in models.rs**

Replace all existing tests to match the new enum variants. Key tests:
- `test_model_endpoints` — verify all 6 models produce correct endpoint strings
- `test_model_display_names` — verify display names
- `test_is_free_tier` — Pro31 should return false, others true (except Custom)
- `test_model_pricing` — verify pricing for each model
- `test_max_output_tokens` — verify 65536 for named models, 8192 for Custom
- `test_custom_model_endpoint` — `Custom("my-model".into())` should produce `models/my-model:generateContent`
- Keep the serialization tests for GeminiRequest as-is

**Step 3: Run tests**

```bash
cd src-tauri && cargo test
```

All tests must pass.

**Step 4: Commit**

```bash
git add src-tauri/src/gemini/models.rs
git commit -m "feat: update GeminiModel enum with 2.5/3.x models and pricing"
```

---

### Task 2: Add UsageSummary struct and wire through responses

**Files:**
- Modify: `src-tauri/src/gemini/models.rs` (add UsageSummary)
- Modify: `src-tauri/src/commands.rs` (add to response structs)

**Step 1: Add UsageSummary to models.rs**

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub estimated_cost_usd: f64,
}
```

**Step 2: Add `tokens_used` to TranscriptionResult in commands.rs**

In commands.rs, modify `TranscriptionResult`:

```rust
pub struct TranscriptionResult {
    pub path: String,
    pub text: String,
    pub segment_index: usize,
    pub start_time: f64,
    pub confidence: f32,
    pub tokens_used: u32,  // NEW
}
```

Add `usage_summary` to both response structs:

```rust
pub struct TranscribeSegmentsResponse {
    pub success: bool,
    pub transcriptions: Vec<TranscriptionResult>,
    pub message: String,
    pub failed_segments: Vec<FailedSegment>,
    pub total_segments: usize,
    pub usage_summary: Option<UsageSummary>,  // NEW
}

pub struct FullPipelineResponse {
    pub success: bool,
    pub segments: Vec<SegmentInfo>,
    pub transcriptions: Vec<TranscriptionResult>,
    pub final_output: String,
    pub message: String,
    pub usage_summary: Option<UsageSummary>,  // NEW
}
```

**Step 3: Wire tokens through the transcription loop in commands.rs**

In `transcribe_segments` (around line 894), after `engine.process_chunk` succeeds, capture `result.tokens_used` into the `TranscriptionResult`. Accumulate totals:

```rust
// Before the loop:
let mut total_prompt_tokens: u32 = 0;
let mut total_completion_tokens: u32 = 0;

// After each successful chunk:
// result.tokens_used is total; prompt/completion split isn't available from Gemini,
// so approximate: prompt = total - (text.len() / 4), completion = text.len() / 4
let estimated_completion = (result.text.len() as u32) / 4;
let estimated_prompt = result.tokens_used.saturating_sub(estimated_completion);
total_prompt_tokens += estimated_prompt;
total_completion_tokens += estimated_completion;
```

At the end, compute usage summary using model pricing:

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

**Step 4: Compile and test**

```bash
cd src-tauri && cargo test
```

Fix any compilation errors (there will be struct construction sites that need the new fields).

**Step 5: Commit**

```bash
git add src-tauri/src/gemini/models.rs src-tauri/src/commands.rs
git commit -m "feat: add UsageSummary and wire token tracking through responses"
```

---

### Task 3: Emit live usage Tauri event

**Files:**
- Modify: `src-tauri/src/commands.rs`

**Step 1: Add UsageUpdateEvent struct**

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

**Step 2: Emit after each successful chunk**

In the transcription loop in `transcribe_segments`, after updating token accumulators, emit:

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

**Step 3: Do the same in the full pipeline path**

Check `orchestrator.rs` for where it emits segment progress events, and add usage tracking there too. The orchestrator uses `TranscriptionEngine::process_chunk` which returns `ChunkTranscription` with `tokens_used`. Accumulate and emit similarly.

**Step 4: Compile**

```bash
cd src-tauri && cargo test
```

**Step 5: Commit**

```bash
git add src-tauri/src/commands.rs src-tauri/src/pipeline/orchestrator.rs
git commit -m "feat: emit transcription-usage-update event after each chunk"
```

---

### Task 4: Update model mappings in commands.rs and orchestrator.rs

**Files:**
- Modify: `src-tauri/src/commands.rs` (line ~788)
- Modify: `src-tauri/src/pipeline/orchestrator.rs` (line ~684)

**Step 1: Update both model resolution functions**

Both functions should use the same mapping. Replace the match arms:

```rust
fn resolve_model(model_id: &str) -> GeminiModel {
    match model_id {
        "gemini-2.5-flash-lite" => GeminiModel::Flash25Lite,
        "gemini-2.5-flash" => GeminiModel::Flash25,
        "gemini-2.5-pro" => GeminiModel::Pro25,
        "gemini-3.1-flash-lite-preview" => GeminiModel::Flash31Lite,
        "gemini-3-flash-preview" => GeminiModel::Flash3,
        "gemini-3.1-pro-preview" => GeminiModel::Pro31,
        // Legacy migrations
        "gemini-2.0-flash" => GeminiModel::Flash25,
        "gemini-2.0-flash-8b" => GeminiModel::Flash25Lite,
        "gemini-1.5-flash" => GeminiModel::Flash25,
        // Custom model — normalize bare ID
        other => GeminiModel::Custom(other.to_string()),
    }
}
```

In `commands.rs` (the match at line ~788), apply the same mapping inline since there's no `resolve_model` function there — it's a direct match. Or extract it into a shared function on `GeminiModel`:

```rust
// In models.rs — add this method:
impl GeminiModel {
    pub fn from_id(model_id: &str) -> Self {
        match model_id {
            "gemini-2.5-flash-lite" => Self::Flash25Lite,
            "gemini-2.5-flash" => Self::Flash25,
            "gemini-2.5-pro" => Self::Pro25,
            "gemini-3.1-flash-lite-preview" => Self::Flash31Lite,
            "gemini-3-flash-preview" => Self::Flash3,
            "gemini-3.1-pro-preview" => Self::Pro31,
            // Legacy migrations
            "gemini-2.0-flash" => Self::Flash25,
            "gemini-2.0-flash-8b" | "gemini-2.0-flash-lite" => Self::Flash25Lite,
            "gemini-1.5-flash" => Self::Flash25,
            // Custom
            other => Self::Custom(other.to_string()),
        }
    }
}
```

Then use `GeminiModel::from_id(&request.model)` in both `commands.rs` and `orchestrator.rs`, removing duplicated match blocks.

**Step 2: Update max_output_tokens usage**

In `transcription.rs`, where `TranscriptionRequest` is built (look for `max_output_tokens: 16_384`), replace with `model.max_output_tokens()`. This is in the `process_chunk` method of `TranscriptionEngine` — trace from the client's `transcribe_with_retry` call.

Also check `commands.rs` for any hardcoded `16384` or `16_384`.

**Step 3: Compile and test**

```bash
cd src-tauri && cargo test
```

**Step 4: Commit**

```bash
git add src-tauri/src/gemini/models.rs src-tauri/src/commands.rs src-tauri/src/pipeline/orchestrator.rs src-tauri/src/gemini/transcription.rs
git commit -m "refactor: centralize model resolution with GeminiModel::from_id()"
```

---

### Task 5: Update frontend — HTML model selector

**Files:**
- Modify: `src/index.html` (lines ~129-133)

**Step 1: Replace model select options**

Replace the current `<select id="transcribeModelSelect">` contents with:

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

**Step 2: Add usage display area**

After the transcription progress bar (find `transcribeProgressText` or `transcribeProgressFill` in HTML), add:

```html
<div id="transcriptionUsage" class="usage-display" style="display: none;">
  <span id="usageTokens"></span> | <span id="usageCost"></span>
</div>
```

Also add a usage summary area in the results/final output section (near where final_output is shown):

```html
<div id="finalUsageSummary" class="usage-summary" style="display: none;"></div>
```

**Step 3: Commit**

```bash
git add src/index.html
git commit -m "feat: update model selector with optgroups and usage display areas"
```

---

### Task 6: Update frontend — TypeScript logic

**Files:**
- Modify: `src/main.ts`
- Modify: `src/services/PersistService.ts`

**Step 1: Add settings migration in PersistService.ts**

In `PersistService.getSettings()`, after retrieving stored settings, migrate old model IDs:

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

**Step 2: Update getModelShortLabel in main.ts**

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

**Step 3: Handle custom model input toggle in main.ts**

Add event listener for model select change (in `bindSettingsWatchers` or `initUI`):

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

When loading settings, if the model value doesn't match any option in select, set select to "custom" and populate the input:

```typescript
// In loadSettings():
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

**Step 4: Listen for usage update events**

Add listener in the event setup section (near `transcription-segment-progress` listener):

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

**Step 5: Display final usage summary**

After receiving the pipeline/transcription response, read `usage_summary` from the response and show it:

```typescript
if (response.usage_summary) {
    const u = response.usage_summary;
    const el = document.getElementById('finalUsageSummary')!;
    el.style.display = 'block';
    el.textContent = `Токены: ${u.total_tokens.toLocaleString()} (prompt: ${u.prompt_tokens.toLocaleString()} / completion: ${u.completion_tokens.toLocaleString()}) | ~$${u.estimated_cost_usd.toFixed(4)}`;
}
```

**Step 6: Reset usage display when starting a new transcription**

At the beginning of the pipeline start function, hide the usage elements:

```typescript
document.getElementById('transcriptionUsage')!.style.display = 'none';
document.getElementById('finalUsageSummary')!.style.display = 'none';
```

**Step 7: Commit**

```bash
git add src/main.ts src/services/PersistService.ts
git commit -m "feat: frontend usage display, custom model input, settings migration"
```

---

### Task 7: Add minimal CSS for usage display

**Files:**
- Modify: `src/styles.css` (or wherever styles live — find the file)

**Step 1: Add styles**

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

**Step 2: Commit**

```bash
git add src/styles.css
git commit -m "style: add usage display and summary styling"
```

---

### Task 8: Final verification

**Step 1: Run all Rust tests**

```bash
cd src-tauri && cargo test
```

All tests must pass.

**Step 2: Build the full app**

```bash
cd src-tauri && cargo build
```

Must compile without errors or warnings.

**Step 3: Verify the TypeScript compiles**

Check how the project builds frontend (likely `npm run build` or similar in root).

**Step 4: Manual smoke test checklist**

- [ ] Model selector shows 3 Stable + 3 Preview models in optgroups
- [ ] Selecting "Custom model..." shows text input
- [ ] Entering custom model ID persists in settings
- [ ] Old model IDs in localStorage get migrated on load
- [ ] During transcription, token count and cost update live below progress bar
- [ ] After transcription completes, final summary shows total tokens and cost
- [ ] Starting a new transcription resets the usage display

**Step 5: Commit any remaining fixes**

```bash
git add -A
git commit -m "fix: address issues found in final verification"
```
