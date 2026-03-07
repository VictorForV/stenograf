# Temperature & Diarization Mode Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Add temperature control slider and diarization mode selector (universal/court) to the transcription pipeline.

**Architecture:** Both features follow the same path: HTML control -> main.ts event handler -> FullPipelineRequest -> TranscribeSegmentsRequest -> TranscriptionOptions -> prompt/API. Temperature already exists in PersistService and orchestrator but is hardcoded in commands.rs. Diarization mode is entirely new across the full stack.

**Tech Stack:** TypeScript (Vite), Rust (Tauri 1.5), HTML/CSS

**Design doc:** `docs/plans/2026-03-07-temperature-and-diarization-mode-design.md`

---

### Task 1: Add DiarizationMode enum and update TranscriptionOptions (Rust backend core)

**Files:**
- Modify: `src-tauri/src/gemini/transcription.rs:18-41`

**Step 1: Add DiarizationMode enum before TranscriptionOptions**

Add after line 16 (before `TranscriptionOptions` struct):

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum DiarizationMode {
    Universal,
    Court,
}

impl Default for DiarizationMode {
    fn default() -> Self {
        DiarizationMode::Universal
    }
}

impl DiarizationMode {
    pub fn from_str(s: &str) -> Self {
        match s {
            "court" => DiarizationMode::Court,
            _ => DiarizationMode::Universal,
        }
    }
}
```

**Step 2: Add `diarization_mode` field to TranscriptionOptions**

Add `pub diarization_mode: DiarizationMode,` after the `speaker_diarization` field (line 22).

Update `Default` impl to include `diarization_mode: DiarizationMode::default(),`.

**Step 3: Run tests to verify nothing breaks**

Run: `cd src-tauri && cargo test --lib gemini::transcription::tests`
Expected: All existing tests PASS (tests use `..Default::default()` so the new field is covered)

**Step 4: Commit**

```
feat(backend): add DiarizationMode enum to TranscriptionOptions
```

---

### Task 2: Add universal prompts and mode-aware prompt/system_instruction selection

**Files:**
- Modify: `src-tauri/src/gemini/transcription.rs:349-700`

**Step 1: Write failing tests for universal mode**

Add new test helpers and tests after existing tests (after line 1041):

```rust
fn make_engine_with_mode(
    speaker_diarization: bool,
    language: Language,
    diarization_mode: DiarizationMode,
) -> TranscriptionEngine {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let client = rt
        .block_on(GeminiClient::new(
            "test-key".to_string(),
            GeminiModel::Flash25,
        ))
        .unwrap();
    let options = TranscriptionOptions {
        speaker_diarization,
        language,
        diarization_mode,
        ..Default::default()
    };
    TranscriptionEngine::new(client, options)
}

// --- Universal mode prompt tests ---

#[test]
fn test_build_prompt_universal_russian() {
    let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Universal);
    let chunk = make_chunk(0.0, 30.0);
    let prompt = engine.build_prompt(&chunk, None);

    assert!(prompt.contains("Идентификация говорящих"));
    assert!(prompt.contains("Спикер 1"));
    assert!(!prompt.contains("Судья"));
    assert!(!prompt.contains("судебного заседания"));
    assert!(prompt.contains("Очистка речи"));
    assert!(prompt.contains("НИКОГДА не пропускай метку говорящего"));
    assert!(prompt.contains("представился"));
    assert!(prompt.contains("НЕ выдумывай"));
}

#[test]
fn test_build_prompt_universal_english() {
    let engine = make_engine_with_mode(true, Language::English, DiarizationMode::Universal);
    let chunk = make_chunk(0.0, 30.0);
    let prompt = engine.build_prompt(&chunk, None);

    assert!(prompt.contains("Speaker Identification"));
    assert!(prompt.contains("Speaker 1"));
    assert!(!prompt.contains("Judge"));
    assert!(!prompt.contains("court hearing"));
    assert!(prompt.contains("Speech Cleanup"));
    assert!(prompt.contains("NEVER omit a speaker label"));
    assert!(prompt.contains("introduced themselves"));
    assert!(prompt.contains("Do NOT invent"));
}

#[test]
fn test_build_prompt_universal_auto_uses_russian() {
    let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Universal);
    let chunk = make_chunk(0.0, 30.0);
    let prompt = engine.build_prompt(&chunk, None);

    assert!(prompt.contains("Идентификация говорящих"));
    assert!(prompt.contains("Спикер 1"));
    assert!(!prompt.contains("Speaker Identification"));
}

#[test]
fn test_build_prompt_court_russian_unchanged() {
    let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Court);
    let chunk = make_chunk(0.0, 30.0);
    let prompt = engine.build_prompt(&chunk, None);

    assert!(prompt.contains("судебного заседания"));
    assert!(prompt.contains("Судья"));
    assert!(prompt.contains("Идентификация участников"));
}

#[test]
fn test_build_prompt_court_auto_uses_russian() {
    let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Court);
    let chunk = make_chunk(0.0, 30.0);
    let prompt = engine.build_prompt(&chunk, None);

    assert!(prompt.contains("судебного заседания"));
    assert!(prompt.contains("Судья"));
}

#[test]
fn test_build_prompt_diarization_off_ignores_mode() {
    let engine = make_engine_with_mode(false, Language::Russian, DiarizationMode::Court);
    let chunk = make_chunk(0.0, 30.0);
    let prompt = engine.build_prompt(&chunk, None);

    assert!(!prompt.contains("судебного заседания"));
    assert!(!prompt.contains("Идентификация"));
}

#[test]
fn test_build_prompt_universal_with_context_continuity() {
    let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Universal);
    let chunk = make_chunk(30.0, 60.0);
    let context = "Спикер 1: Привет".to_string();
    let prompt = engine.build_prompt(&chunk, Some(&context));

    assert!(prompt.contains("предыдущем сегменте"));
    assert!(prompt.contains("те же обозначения"));
}

// --- Universal mode system_instruction tests ---

#[test]
fn test_system_instruction_universal_russian() {
    let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Universal);
    let instruction = engine.build_system_instruction();
    assert!(instruction.is_some());
    let text = instruction.unwrap();
    assert!(text.contains("стенографист"));
    assert!(!text.contains("судебный"));
}

#[test]
fn test_system_instruction_universal_english() {
    let engine = make_engine_with_mode(true, Language::English, DiarizationMode::Universal);
    let instruction = engine.build_system_instruction();
    assert!(instruction.is_some());
    let text = instruction.unwrap();
    assert!(text.contains("transcriptionist"));
    assert!(!text.contains("court"));
}

#[test]
fn test_system_instruction_universal_auto_uses_russian() {
    let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Universal);
    let instruction = engine.build_system_instruction();
    assert!(instruction.is_some());
    let text = instruction.unwrap();
    assert!(text.contains("стенографист"));
}

#[test]
fn test_system_instruction_court_russian() {
    let engine = make_engine_with_mode(true, Language::Russian, DiarizationMode::Court);
    let instruction = engine.build_system_instruction();
    assert!(instruction.is_some());
    let text = instruction.unwrap();
    assert!(text.contains("судебный"));
    assert!(text.contains("стенографист"));
}

#[test]
fn test_system_instruction_court_auto_uses_russian() {
    let engine = make_engine_with_mode(true, Language::Auto, DiarizationMode::Court);
    let instruction = engine.build_system_instruction();
    assert!(instruction.is_some());
    let text = instruction.unwrap();
    assert!(text.contains("судебный"));
}
```

**Step 2: Run tests to verify they fail**

Run: `cd src-tauri && cargo test --lib gemini::transcription::tests`
Expected: New tests FAIL (no universal prompts exist yet, `make_engine_with_mode` not yet defined for compiler)

**Step 3: Update `build_prompt` to select prompt by mode**

In `build_prompt` (line 369), change the diarization block. Replace:
```rust
if self.options.speaker_diarization {
    let is_russian = matches!(self.options.language, Language::Russian);

    if is_russian {
        // ... court russian prompt
    } else {
        // ... court english prompt
    }
}
```

With:
```rust
if self.options.speaker_diarization {
    let is_russian = matches!(self.options.language, Language::Russian | Language::Auto);

    match self.options.diarization_mode {
        DiarizationMode::Court => {
            if is_russian {
                // ... existing court russian prompt (unchanged)
            } else {
                // ... existing court english prompt (unchanged)
            }
        }
        DiarizationMode::Universal => {
            if is_russian {
                self.build_universal_prompt_ru(&mut prompt, context);
            } else {
                self.build_universal_prompt_en(&mut prompt, context);
            }
        }
    }
}
```

Note the key change: `Language::Auto` now maps to `is_russian = true` (was false before).

Also update the court branch: the existing `if is_russian` / `else` blocks move inside `DiarizationMode::Court`.

**Step 4: Add universal prompt methods**

Add to `impl TranscriptionEngine`:

```rust
fn build_universal_prompt_ru(&self, prompt: &mut String, context: Option<&String>) {
    prompt.push_str("\n\n# Задача\n\n");
    prompt.push_str("Точно транскрибировать аудиозапись по репликам говорящих.\n\n");
    prompt.push_str("# Идентификация говорящих\n\n");
    prompt.push_str(
        "— Раздели реплики по говорящим. По умолчанию используй обозначения: \
         Спикер 1, Спикер 2, Спикер 3 и т.д.\n",
    );
    prompt.push_str(
        "— Если говорящий представился или его явно назвали по имени — используй это имя далее.\n",
    );
    prompt.push_str(
        "— НЕ выдумывай имена и роли говорящих. Используй только те, которые явно прозвучали в аудио.\n",
    );
    prompt.push_str(
        "— Сохраняй одинаковые обозначения говорящих на протяжении всего сегмента.\n",
    );
    prompt.push_str(
        "— НИКОГДА не пропускай метку говорящего. Каждая реплика ОБЯЗАНА иметь префикс с обозначением говорящего.\n",
    );

    if context.is_some() {
        prompt.push_str(
            "— [если есть контекст] В предыдущем сегменте уже были определены говорящие — \
             сохраняй те же обозначения для тех же голосов.\n",
        );
    }

    prompt.push_str("\n# Очистка речи\n\n");
    prompt.push_str("— Транскрипция должна быть дословной, за исключением следующего:\n");
    prompt.push_str("  — Удаляй паузы хезитации: «э-э», «м-м», «а-а», «хм» и подобные.\n");
    prompt.push_str(
        "  — Удаляй слова-паразиты: эм, ну, вот, как бы, типа, значит, то есть, короче.\n",
    );
    prompt.push_str(
        "  — Удаляй фальстарты и самоисправления — оставляй только исправленную версию.\n",
    );
    prompt.push_str("  — Удаляй заикания и повторы слов.\n");
    prompt.push_str(
        "— Используй пунктуацию для обозначения естественных пауз вместо слов-паразитов.\n\n",
    );
    prompt.push_str("# Формат вывода\n\n");
    prompt.push_str("[HH:MM:SS.mmm] Говорящий: текст реплики\n\n");
    prompt.push_str("Пример:\n");
    prompt.push_str("[00:00:03.000] Спикер 1: Добрый день, начинаем совещание.\n");
    prompt.push_str("[00:00:08.500] Спикер 2: Здравствуйте, у меня вопрос по повестке.\n");
    prompt.push_str("[00:00:12.200] Алексей: Давайте начнём с первого пункта.\n");
}

fn build_universal_prompt_en(&self, prompt: &mut String, context: Option<&String>) {
    prompt.push_str("\n\n# Task\n\n");
    prompt.push_str("Accurately transcribe the audio recording by utterances of the speakers.\n\n");
    prompt.push_str("# Speaker Identification\n\n");
    prompt.push_str(
        "— Split utterances by speakers. By default use designations: \
         Speaker 1, Speaker 2, Speaker 3, etc.\n",
    );
    prompt.push_str(
        "— If a speaker introduced themselves or was explicitly called by name, use that name going forward.\n",
    );
    prompt.push_str(
        "— Do NOT invent names or roles for speakers. Only use those explicitly heard in the audio.\n",
    );
    prompt.push_str(
        "— Keep the same speaker designations consistent throughout the segment.\n",
    );
    prompt.push_str(
        "— NEVER omit a speaker label. Every utterance MUST have a speaker designation prefix.\n",
    );

    if context.is_some() {
        prompt.push_str(
            "— [if context exists] Speakers were already identified in the previous segment — \
             keep the same designations for the same voices.\n",
        );
    }

    prompt.push_str("\n# Speech Cleanup\n\n");
    prompt.push_str("— The transcription must be verbatim, except for the following:\n");
    prompt.push_str("  — Remove hesitation pauses: \"uh\", \"um\", \"hmm\" and similar.\n");
    prompt.push_str(
        "  — Remove filler words: like, you know, so, basically, actually, I mean, sort of, kind of.\n",
    );
    prompt.push_str(
        "  — Remove false starts and self-corrections — keep only the corrected version.\n",
    );
    prompt.push_str("  — Remove stutters and word repetitions.\n");
    prompt.push_str(
        "— Use punctuation to indicate natural pauses instead of filler words.\n\n",
    );
    prompt.push_str("# Output Format\n\n");
    prompt.push_str("[HH:MM:SS.mmm] Speaker: utterance text\n\n");
    prompt.push_str("Example:\n");
    prompt.push_str("[00:00:03.000] Speaker 1: Good afternoon, let's start the meeting.\n");
    prompt.push_str("[00:00:08.500] Speaker 2: Hello, I have a question about the agenda.\n");
    prompt.push_str("[00:00:12.200] Alex: Let's begin with the first item.\n");
}
```

**Step 5: Update `build_system_instruction` for mode-awareness**

Replace `build_system_instruction` (lines 688-700):

```rust
fn build_system_instruction(&self) -> Option<String> {
    if !self.options.speaker_diarization {
        return None;
    }

    let is_russian = matches!(self.options.language, Language::Russian | Language::Auto);

    let instruction = match self.options.diarization_mode {
        DiarizationMode::Court => {
            if is_russian {
                "Ты — профессиональный судебный секретарь-стенографист."
            } else {
                "You are a professional court clerk and stenographer."
            }
        }
        DiarizationMode::Universal => {
            if is_russian {
                "Ты — профессиональный стенографист."
            } else {
                "You are a professional transcriptionist."
            }
        }
    };

    Some(instruction.to_string())
}
```

**Step 6: Update existing tests for language=auto behavior change**

The `make_engine` helper creates engines with `Language::Auto`. Now `Auto` maps to Russian prompts. Update these tests:

- `test_build_prompt_diarization_on_auto_includes_english_speaker_instructions` — now expects Russian content (rename to `..._russian_...`)
- `test_build_prompt_diarization_on_auto_includes_english_filler_removal` — now expects Russian content
- `test_build_prompt_diarization_with_context_includes_continuity_auto` — now expects Russian continuity text
- `test_build_system_instruction_diarization_on_auto` — now expects Russian system instruction

These existing tests use `make_engine(true)` which creates a court-mode engine (via `..Default::default()` which is now `Universal`). Since `make_engine` doesn't set `diarization_mode`, it will default to `Universal`. The existing tests that check for court-specific content ("Judge", "court hearing", etc.) need to be updated to explicitly use `DiarizationMode::Court`.

Update `make_engine_with_language` to accept a diarization mode or update existing tests to use `make_engine_with_mode`:

```rust
fn make_engine(speaker_diarization: bool) -> TranscriptionEngine {
    // Default mode is now Universal; existing court tests must use make_engine_with_mode
    make_engine_with_language(speaker_diarization, Language::Auto)
}
```

Update all existing court-specific tests to use `make_engine_with_mode(..., DiarizationMode::Court)`.

Update all `Language::Auto` tests to expect Russian prompt content instead of English.

**Step 7: Run all tests**

Run: `cd src-tauri && cargo test --lib gemini::transcription::tests`
Expected: ALL tests PASS

**Step 8: Commit**

```
feat(backend): add universal diarization prompts and mode-aware selection

- Universal prompts for Russian and English
- Auto language now uses Russian prompts
- system_instruction varies by mode
```

---

### Task 3: Wire temperature and diarization_mode through commands.rs

**Files:**
- Modify: `src-tauri/src/commands.rs:722-728, 772-785, 832-839, 1125-1141, 1374-1380`

**Step 1: Add fields to request structs**

In `TranscribeSegmentsRequest` (line 722), add after `speaker_diarization`:
```rust
pub temperature: f32,
pub diarization_mode: String,
```

In `FullPipelineRequest` (line 772), add after `speaker_diarization`:
```rust
pub temperature: f32,
pub diarization_mode: String,
```

In `PipelineSettingsData` (line 1125), add after `speaker_diarization`:
```rust
pub diarization_mode: String,
```

(Note: `temperature` already exists in `PipelineSettingsData` at line 1133)

**Step 2: Update TranscriptionOptions construction in `transcribe_segments`**

At line 832-839, change:
```rust
let options = TranscriptionOptions {
    language,
    include_timestamps: request.include_timestamps,
    speaker_diarization: request.speaker_diarization,
    punctuation_mode: PunctuationMode::Auto,
    output_format: OutputFormat::PlainText,
    temperature: 0.0,
    context_window: 500,
};
```

To:
```rust
let options = TranscriptionOptions {
    language,
    include_timestamps: request.include_timestamps,
    speaker_diarization: request.speaker_diarization,
    diarization_mode: DiarizationMode::from_str(&request.diarization_mode),
    punctuation_mode: PunctuationMode::Auto,
    output_format: OutputFormat::PlainText,
    temperature: request.temperature,
    context_window: 500,
};
```

Add import at top of `transcribe_segments`:
```rust
use crate::gemini::transcription::DiarizationMode;
```

**Step 3: Update TranscribeSegmentsRequest construction in `run_full_transcription_pipeline`**

At line 1374-1380, change:
```rust
let transcribe_request = TranscribeSegmentsRequest {
    segments: audio_result.segments.clone(),
    model: request.model,
    language: request.language,
    include_timestamps: request.include_timestamps,
    speaker_diarization: request.speaker_diarization,
};
```

To:
```rust
let transcribe_request = TranscribeSegmentsRequest {
    segments: audio_result.segments.clone(),
    model: request.model,
    language: request.language,
    include_timestamps: request.include_timestamps,
    speaker_diarization: request.speaker_diarization,
    temperature: request.temperature,
    diarization_mode: request.diarization_mode,
};
```

**Step 4: Build and verify**

Run: `cd src-tauri && cargo build`
Expected: Compiles successfully

**Step 5: Commit**

```
feat(backend): wire temperature and diarization_mode through commands
```

---

### Task 4: Update PipelineConfig and orchestrator for diarization_mode

**Files:**
- Modify: `src-tauri/src/pipeline/orchestrator.rs:19-68, 721-731, 758-775`

**Step 1: Add `diarization_mode` to PipelineConfig**

At line 32 (after `speaker_diarization`), add:
```rust
pub diarization_mode: Option<String>,
```

In `Default` impl (line 63 after `speaker_diarization: false,`), add:
```rust
diarization_mode: Some("universal".to_string()),
```

**Step 2: Update `build_transcription_options`**

At line 721-731, add `diarization_mode` to the constructed `TranscriptionOptions`:

```rust
fn build_transcription_options(&self, config: &PipelineConfig) -> TranscriptionOptions {
    TranscriptionOptions {
        language: Self::resolve_language(config.language.as_deref()),
        include_timestamps: config.include_timestamps,
        speaker_diarization: config.speaker_diarization,
        diarization_mode: DiarizationMode::from_str(
            config.diarization_mode.as_deref().unwrap_or("universal"),
        ),
        punctuation_mode: PunctuationMode::Auto,
        output_format: OutputFormat::PlainText,
        temperature: config.temperature,
        context_window: config.context_window,
    }
}
```

Add import at top of file:
```rust
use crate::gemini::transcription::DiarizationMode;
```

**Step 3: Update `calculate_config_hash`**

At line 766 (after `hasher.update([config.speaker_diarization as u8]);`), add:

```rust
if config.speaker_diarization {
    if let Some(mode) = &config.diarization_mode {
        hasher.update(mode.as_bytes());
    }
}
```

**Step 4: Update existing orchestrator tests**

In `orchestrator_tests.rs`, update `test_pipeline_config_default` to verify the new field:
```rust
assert_eq!(config.diarization_mode, Some("universal".to_string()));
```

Update `test_build_transcription_options` to include and verify `diarization_mode`:
```rust
let config = PipelineConfig {
    language: Some("ru".to_string()),
    include_timestamps: true,
    speaker_diarization: false,
    diarization_mode: Some("court".to_string()),
    temperature: 0.5,
    context_window: 1000,
    ..PipelineConfig::default()
};

let options = pipeline.build_transcription_options(&config);
// ... existing asserts ...
assert!(matches!(options.diarization_mode, DiarizationMode::Court));
```

Add new test:
```rust
#[test]
fn test_config_hash_ignores_diarization_mode_when_off() {
    let pipeline = TranscriptionPipeline::new();
    let config1 = PipelineConfig {
        speaker_diarization: false,
        diarization_mode: Some("universal".to_string()),
        ..PipelineConfig::default()
    };
    let config2 = PipelineConfig {
        speaker_diarization: false,
        diarization_mode: Some("court".to_string()),
        ..PipelineConfig::default()
    };
    assert_eq!(
        pipeline.calculate_config_hash(&config1),
        pipeline.calculate_config_hash(&config2),
    );
}

#[test]
fn test_config_hash_differs_by_diarization_mode_when_on() {
    let pipeline = TranscriptionPipeline::new();
    let config1 = PipelineConfig {
        speaker_diarization: true,
        diarization_mode: Some("universal".to_string()),
        ..PipelineConfig::default()
    };
    let config2 = PipelineConfig {
        speaker_diarization: true,
        diarization_mode: Some("court".to_string()),
        ..PipelineConfig::default()
    };
    assert_ne!(
        pipeline.calculate_config_hash(&config1),
        pipeline.calculate_config_hash(&config2),
    );
}
```

**Step 5: Run tests**

Run: `cd src-tauri && cargo test --lib pipeline`
Expected: ALL tests PASS

**Step 6: Commit**

```
feat(backend): add diarization_mode to PipelineConfig and config hash
```

---

### Task 5: Frontend — add temperature UI controls

**Files:**
- Modify: `src/index.html:163-172`
- Modify: `src/main.ts:367-397, 479-520, 529-561, 648-765`

**Step 1: Add HTML controls in transcription accordion**

In `src/index.html`, after the `speakerDiarization` settings-group (line 171, before the closing `</div>` of settings-grid), add:

```html
<div class="settings-group settings-group-full">
  <label class="form-label" for="temperatureRange">Температура</label>
  <div style="display: flex; align-items: center; gap: 12px;">
    <input type="range" class="form-range" id="temperatureRange" min="0" max="2" step="0.1" value="0">
    <input type="text" class="form-input" id="temperatureInput" value="0.0" style="width: 64px; text-align: center;">
  </div>
</div>
```

**Step 2: Add settings watchers and sync logic in main.ts**

In `bindSettingsWatchers` (around line 413-435), add `'temperatureRange'` and `'temperatureInput'` to the watched IDs list.

Add synchronization logic. After the existing watchers setup, add:

```typescript
// Temperature slider <-> input sync
const tempRange = document.getElementById('temperatureRange') as HTMLInputElement;
const tempInput = document.getElementById('temperatureInput') as HTMLInputElement;

tempRange.addEventListener('input', () => {
  tempInput.value = parseFloat(tempRange.value).toFixed(1);
  this.saveCurrentSettings();
  this.updateAccordionSummaries();
});

tempInput.addEventListener('input', () => {
  // Normalize comma to dot for Russian locale
  tempInput.value = tempInput.value.replace(',', '.');
});

tempInput.addEventListener('blur', () => {
  let val = parseFloat(tempInput.value.replace(',', '.'));
  if (isNaN(val)) val = 0.0;
  val = Math.round(Math.max(0, Math.min(2, val)) * 10) / 10;
  tempInput.value = val.toFixed(1);
  tempRange.value = val.toString();
  this.saveCurrentSettings();
  this.updateAccordionSummaries();
});
```

**Step 3: Load temperature in `loadSettings`**

In `loadSettings` (after line 513), add:

```typescript
const tempRange = document.getElementById('temperatureRange') as HTMLInputElement;
const tempInput = document.getElementById('temperatureInput') as HTMLInputElement;
tempRange.value = s.temperature.toString();
tempInput.value = s.temperature.toFixed(1);
```

**Step 4: Save temperature in `doSaveSettings`**

In `doSaveSettings` (line 537, in the `updateSettings` call), add to the settings object:

```typescript
temperature: (() => {
  const val = parseFloat(
    (document.getElementById('temperatureInput') as HTMLInputElement).value.replace(',', '.')
  );
  return isNaN(val) ? 0.0 : Math.round(Math.max(0, Math.min(2, val)) * 10) / 10;
})(),
```

**Step 5: Pass temperature in `runPipeline`**

In `runPipeline` (around line 681-687), add after `speakerDiarization`:

```typescript
const temperature = parseFloat(
  (document.getElementById('temperatureInput') as HTMLInputElement).value.replace(',', '.')
) || 0.0;
```

In the invoke call (line 750-763), add after `speaker_diarization`:

```typescript
temperature,
```

**Step 6: Update accordion summary**

In `updateAccordionSummaries` (line 384-387), update the transcribe summary to conditionally show temperature:

```typescript
const tempVal = parseFloat(
  (document.getElementById('temperatureInput') as HTMLInputElement).value.replace(',', '.')
) || 0;
const parts = [modelLabel, langLabel];
if (timestamps) parts.push('таймкоды');
if (tempVal !== 0) parts.push(`t=${tempVal.toFixed(1)}`);
transcribeSummary.textContent = parts.join(', ');
```

**Step 7: Verify in dev mode**

Run: `npm run tauri:dev`
Expected: Temperature slider appears in Transcription section, syncs with input, saves between reloads

**Step 8: Commit**

```
feat(frontend): add temperature slider and input controls
```

---

### Task 6: Frontend — add diarization mode selector

**Files:**
- Modify: `src/index.html:163-172`
- Modify: `src/main.ts`
- Modify: `src/services/PersistService.ts:1-56, 220-288`
- Modify: `src/types/index.ts:102-117`

**Step 1: Add `diarizationMode` type and field**

In `src/types/index.ts`, add to `PipelineConfig` (after line 113):
```typescript
diarization_mode: 'universal' | 'court';
```

In `src/services/PersistService.ts`, add to `PipelineSettings` interface (after line 17):
```typescript
diarizationMode: 'universal' | 'court';
```

In `DEFAULT_SETTINGS` (after line 45):
```typescript
diarizationMode: 'universal',
```

In `validateSettings` (after line 253, the `speakerDiarization` block), add:
```typescript
const validModes = ['universal', 'court'];
if (typeof settings.diarizationMode === 'string' && validModes.includes(settings.diarizationMode)) {
  validated.diarizationMode = settings.diarizationMode as 'universal' | 'court';
}
```

**Step 2: Add HTML select control**

In `src/index.html`, after the `speakerDiarization` settings-group (line 171) and **before** the temperature group added in Task 5, add:

```html
<div class="settings-group" id="diarizationModeGroup" style="display: none;">
  <label class="form-label" for="diarizationModeSelect">Режим определения спикеров</label>
  <select class="form-input" id="diarizationModeSelect">
    <option value="universal" selected>Универсальный</option>
    <option value="court">Судебное заседание</option>
  </select>
</div>
```

**Step 3: Add show/hide logic and event handlers in main.ts**

Add a method to toggle diarization mode visibility (add near bindSettingsWatchers):

```typescript
private updateDiarizationModeVisibility(): void {
  const diarizationOn = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;
  const modeGroup = document.getElementById('diarizationModeGroup')!;
  modeGroup.style.display = diarizationOn ? '' : 'none';
}
```

In `bindSettingsWatchers`, add listener for `speakerDiarization` checkbox:

```typescript
document.getElementById('speakerDiarization')!.addEventListener('change', () => {
  this.updateDiarizationModeVisibility();
  this.saveCurrentSettings();
  this.updateAccordionSummaries();
});

document.getElementById('diarizationModeSelect')!.addEventListener('change', () => {
  this.saveCurrentSettings();
  this.updateAccordionSummaries();
});
```

**Step 4: Load diarization mode in `loadSettings`**

After the `speakerDiarization` line (line 513), add:

```typescript
(document.getElementById('diarizationModeSelect') as HTMLSelectElement).value =
  s.diarizationMode || 'universal';
this.updateDiarizationModeVisibility();
```

**Step 5: Save diarization mode in `doSaveSettings`**

In the `updateSettings` call (line 537), add:

```typescript
diarizationMode: (document.getElementById('diarizationModeSelect') as HTMLSelectElement).value as 'universal' | 'court',
```

**Step 6: Pass diarization_mode in `runPipeline`**

After the `temperature` variable (added in Task 5), add:

```typescript
const diarizationMode = (document.getElementById('diarizationModeSelect') as HTMLSelectElement).value;
```

In the invoke call, add after `temperature`:

```typescript
diarization_mode: diarizationMode,
```

**Step 7: Update accordion summary for diarization**

In `updateAccordionSummaries`, update the transcribe summary:

```typescript
const diarizationOn = (document.getElementById('speakerDiarization') as HTMLInputElement).checked;
if (diarizationOn) {
  const modeSelect = document.getElementById('diarizationModeSelect') as HTMLSelectElement;
  const modeLabel = modeSelect.options[modeSelect.selectedIndex]?.text || '';
  parts.push(modeLabel.toLowerCase());
}
```

**Step 8: Verify in dev mode**

Run: `npm run tauri:dev`
Expected: Diarization mode select appears when "Определять спикеров" is checked, hides when unchecked, saves between reloads

**Step 9: Commit**

```
feat(frontend): add diarization mode selector (universal/court)
```

---

### Task 7: Full integration test

**Step 1: Build the full application**

Run: `npm run tauri:build`
Expected: Build succeeds

**Step 2: Run all Rust tests**

Run: `cd src-tauri && cargo test`
Expected: ALL tests PASS

**Step 3: Manual smoke test**

1. Open the app
2. Verify temperature slider appears in Расшифровка, default 0.0
3. Drag slider to 0.5 — input field updates to 0.5
4. Type "1,3" in input — normalizes to "1.3", slider syncs
5. Type "5" — clamps to "2.0"
6. Accordion summary shows "t=0.5" when temp != 0, hides when 0.0
7. Check "Определять спикеров" — mode select appears with "Универсальный" default
8. Switch to "Судебное заседание" — saves
9. Uncheck "Определять спикеров" — mode select hides
10. Reload page — all settings persisted

**Step 4: Commit**

```
chore: verify full integration of temperature and diarization mode
```
