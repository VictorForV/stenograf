# Enhanced Speaker Diarization and Clean Transcription

## Overview

Enhance the existing speaker diarization feature by replacing the minimal one-line prompt with a comprehensive,
best-practices-driven prompt system. When the "Определять спикеров" checkbox is enabled, the model receives:
(1) a system instruction establishing a professional transcriptionist persona, (2) detailed speaker identification/role
detection instructions, and (3) filler word and hesitation removal rules. Based on official Google Gemini API audio
documentation and recommended practices.

## Context

- Files involved:
  - `src-tauri/src/gemini/models.rs` - GeminiRequest struct (add system_instruction)
  - `src-tauri/src/gemini/client.rs` - TranscriptionRequest and API call (pass system_instruction)
  - `src-tauri/src/gemini/transcription.rs` - Prompt building logic (enhance diarization prompt, add system instruction builder)
- Related patterns: Prompt is built dynamically in `TranscriptionEngine::build_prompt()`. GeminiRequest is assembled in `GeminiClient::transcribe_audio()`.
- Dependencies: None (all changes are internal to existing modules)

## Key research findings (Google Gemini API docs)

- Gemini has NO dedicated API parameters for speaker diarization - it is entirely prompt-driven
- Google recommends using `system_instruction` for behavioral/persona instructions
- Few-shot examples and explicit output format instructions improve diarization quality
- Filler word removal is also prompt-driven
- Speaker label consistency across multi-chunk processing needs explicit prompt guidance

## Development Approach

- **Testing approach**: Regular (code first, then tests)
- Complete each task fully before moving to the next
- **CRITICAL: every task MUST include new/updated tests**
- **CRITICAL: all tests must pass before starting next task**

## Implementation Steps

### Task 1: Add system_instruction support to GeminiRequest

**Files:**
- Modify: `src-tauri/src/gemini/models.rs`

- [x] Add `system_instruction: Option<Content>` field to `GeminiRequest` with `#[serde(skip_serializing_if = "Option::is_none")]`
- [x] Write test that serializes GeminiRequest with and without system_instruction to verify correct JSON output
- [x] Run project test suite - must pass before task 2

### Task 2: Thread system_instruction through the client layer

**Files:**
- Modify: `src-tauri/src/gemini/client.rs`

- [ ] Add `system_instruction: Option<String>` field to `TranscriptionRequest`
- [ ] In `transcribe_audio()`, convert the optional string into `Option<Content>` and set it on `GeminiRequest`
- [ ] Update `test_connection()` to include the new field (set to None)
- [ ] Write test verifying system_instruction is properly converted and set
- [ ] Run project test suite - must pass before task 3

### Task 3: Enhance diarization prompt and add system instruction

**Files:**
- Modify: `src-tauri/src/gemini/transcription.rs`

- [ ] Add method `build_system_instruction(&self) -> Option<String>` that returns a professional transcriptionist system instruction when `speaker_diarization` is true (persona: accurate transcription, speaker identification, clean output)
- [ ] Replace the single-line diarization prompt in `build_prompt()` with a comprehensive instruction block covering:
    - Speaker identification by voice characteristics
    - Using actual names when speakers address each other, otherwise "Спикер 1", "Спикер 2" etc.
    - New line on speaker change, format: "Speaker Name: text"
    - Consistent speaker labels across the segment
    - When context from previous chunk exists - maintain same speaker labels
- [ ] Add filler word and hesitation removal instructions to the diarization prompt block:
    - Remove filler words (эм, ээ, ну, вот, как бы, типа, значит, то есть, короче, um, uh, hmm, like, you know)
    - Remove false starts, self-corrections (keep corrected version)
    - Remove stutters and word repetitions
    - Use punctuation to indicate natural pauses instead
- [ ] In `process_chunk()`, call `build_system_instruction()` and pass result into TranscriptionRequest
- [ ] Write tests:
    - Test that `build_prompt()` with `speaker_diarization: true` includes speaker identification instructions and filler removal instructions
    - Test that `build_prompt()` with `speaker_diarization: false` does NOT include these instructions
    - Test that `build_system_instruction()` returns Some when diarization is on, None when off
    - Test that diarization prompt includes context continuity instructions when previous context exists
- [ ] Run project test suite - must pass before task 4

### Task 4: Verify acceptance criteria

- [ ] Run full test suite (`cargo test` in src-tauri/)
- [ ] Run linter (`cargo clippy` in src-tauri/)
- [ ] Verify: when `speaker_diarization: false`, behavior is unchanged from current
- [ ] Verify: when `speaker_diarization: true`, prompt contains detailed speaker ID, filler removal, and format instructions
- [ ] Verify: system_instruction is set only when diarization is enabled

### Task 5: Update documentation

- [ ] Update CLAUDE.md if internal patterns changed
- [ ] Move this plan to `docs/plans/completed/`
