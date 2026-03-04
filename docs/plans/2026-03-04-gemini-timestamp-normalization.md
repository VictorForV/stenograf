# Gemini Timestamp Normalization — Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Fix broken Gemini timestamp handling so merged transcriptions keep correct timecodes across all chunks without regressing existing bracketed `HH:MM:SS` parsing.

**Architecture:** Three coordinated fixes:
1. Add shared, context-aware normalization and timestamp extraction helpers in `transcription.rs`.
2. Normalize in the Gemini pipeline twice: once in `client.rs` before structured extraction, then again in `post_process` with chunk-duration context and rebuild the final timestamp list from normalized text.
3. Harden `merger.rs` only for unambiguous Gemini colon-ms forms, while preserving legacy bracketed `HH:MM:SS` inputs such as `[00:00:05]`.

**Tech Stack:** Rust, `regex`, existing test infrastructure (`cd src-tauri && cargo test`)

---

## Background

Gemini can return inline timestamps in multiple inconsistent formats within the same response:

| Format | Example | Intended meaning | Today |
|--------|---------|------------------|-------|
| Canonical | `[00:00:00.000]` | 0s | Works |
| Gemini colon-ms, 3-digit | `[01:12:600]` | 72.6s | Fails to parse |
| Gemini colon-ms, 1-digit | `[01:42:0]` | 102.0s | Fails to parse |
| Gemini colon-ms, ambiguous 2-digit | `[00:12:00]` | 12.0s | Ambiguous |
| Legacy bracketed HH:MM:SS | `[00:00:05]` | 5.0s | Already supported |

There are two separate problems:

1. `client.rs` extracts structured timestamps from raw Gemini text before `post_process`, so if the inline text is inconsistent, the `timestamps` field is already wrong or incomplete.
2. The syntax `[A:B:C]` is ambiguous:
   - In Gemini responses it can mean `MM:SS:ms`
   - In existing imported text files it may already mean `HH:MM:SS`

The implementation must not treat every colon-only triple as Gemini-style, because that would turn `[00:00:05]` into `50ms`, which is wrong.

### Required rule set

Use one shared rule set everywhere:

1. If the third component has 1 digit, 3 digits, or a 2-digit value greater than `59`, it is unambiguously Gemini `MM:SS:ms`.
2. If the third component has exactly 2 digits in the range `00..59`, it is ambiguous.
3. For ambiguous `00..59` two-digit triples:
   - Treat them as Gemini `MM:SS:ms` only when there is context proving the response is Gemini-style:
     - the same text contains at least one unambiguous Gemini colon-ms timestamp, or
     - a known `max_expected_seconds` (chunk duration) rules out the `HH:MM:SS` interpretation.
   - Otherwise leave them unchanged to preserve existing bracketed `HH:MM:SS` inputs.

This gives:

- Mixed Gemini output like `[00:03:300] ... [00:12:00]` normalizes correctly.
- A standalone legacy line like `[00:00:05] Hello` remains a 5-second timestamp.
- Short-chunk pipeline output can resolve ambiguous `[00:12:00]` using the chunk duration.

---

## Task 1: Add shared normalization and extraction helpers

**Files:**
- Modify: `src-tauri/src/gemini/transcription.rs`

### Step 1: Add tests to the existing `#[cfg(test)] mod tests`

Do not create a second `mod tests`; append to the existing one.

Add tests for:

```rust
    // --- normalize_gemini_timestamps / extract_timestamps_from_text ---

    #[test]
    fn test_normalize_unambiguous_gemini_3digit() {
        assert_eq!(
            normalize_gemini_timestamps("[01:12:600] Привет", None),
            "[00:01:12.600] Привет"
        );
    }

    #[test]
    fn test_normalize_unambiguous_gemini_1digit() {
        assert_eq!(
            normalize_gemini_timestamps("[01:42:0] Текст", None),
            "[00:01:42.000] Текст"
        );
    }

    #[test]
    fn test_normalize_ambiguous_two_digit_when_response_is_clearly_gemini() {
        let input = "[00:03:300] Первая\n[00:12:00] Вторая";
        let expected = "[00:00:03.300] Первая\n[00:00:12.000] Вторая";
        assert_eq!(normalize_gemini_timestamps(input, None), expected);
    }

    #[test]
    fn test_normalize_ambiguous_two_digit_with_chunk_duration_hint() {
        assert_eq!(
            normalize_gemini_timestamps("[00:12:00] Текст", Some(30.0)),
            "[00:00:12.000] Текст"
        );
    }

    #[test]
    fn test_normalize_ambiguous_two_digit_without_context_preserves_legacy_hh_mm_ss() {
        assert_eq!(
            normalize_gemini_timestamps("[00:00:05] Hello", None),
            "[00:00:05] Hello"
        );
    }

    #[test]
    fn test_extract_timestamps_from_normalized_text() {
        let text = "[00:00:03.300] Первая\n[00:00:12.000] Вторая";
        let timestamps = extract_timestamps_from_text(text);
        assert_eq!(timestamps.len(), 2);
        assert!((timestamps[0].start - 3.3).abs() < 0.001);
        assert_eq!(timestamps[0].text, "Первая");
        assert!((timestamps[1].start - 12.0).abs() < 0.001);
        assert_eq!(timestamps[1].text, "Вторая");
    }

    #[test]
    fn test_normalize_preserves_non_timestamp_brackets() {
        assert_eq!(
            normalize_gemini_timestamps("[01:12:600] Он сказал [что-то] важное", None),
            "[00:01:12.600] Он сказал [что-то] важное"
        );
    }
```

Run:

```bash
cd src-tauri && cargo test normalize_ -- --nocapture
```

Expected: fail, because the new helpers do not exist yet.

### Step 2: Implement shared helpers before `impl TranscriptionEngine`

Add:

1. `pub(crate) fn normalize_gemini_timestamps(text: &str, max_expected_seconds: Option<f64>) -> String`
2. `pub(crate) fn extract_timestamps_from_text(text: &str) -> Vec<Timestamp>`
3. A small private helper for parsing canonical timestamp lines if that keeps the code clear

Implementation requirements:

1. Use `lazy_static` + `Regex`.
2. Keep already-canonical timestamps (`[HH:MM:SS.mmm]` and `[HH:MM:SS,mmm]`) unchanged.
3. Use a two-pass strategy:
   - First pass: detect whether the text contains any unambiguous Gemini colon-ms timestamps.
   - Second pass: normalize each line using the rule set from the Background section.
4. For ambiguous two-digit `00..59` third components:
   - Compute both interpretations:
     - `hh_mm_ss = a * 3600 + b * 60 + c`
     - `mm_ss_ms = a * 60 + b + (c * 10) / 1000`
   - Normalize to Gemini only if:
     - the text already contains an unambiguous Gemini colon-ms timestamp, or
     - `max_expected_seconds` is present and `hh_mm_ss > max_expected_seconds + 1.0` while `mm_ss_ms <= max_expected_seconds + 1.0`
   - Otherwise leave the original bracketed timestamp unchanged.
5. For `extract_timestamps_from_text`, parse only canonical bracketed timestamps and return `Vec<Timestamp>` using the same placeholder `end = start + 5.0` behavior that `client.rs` already uses today.

Important note for 2-digit millisecond conversion:

- `"00"` -> `000ms`
- `"05"` -> `050ms`
- `"20"` -> `200ms`

So the implementation should multiply a 2-digit Gemini suffix by `10`, not by `1`.

Run:

```bash
cd src-tauri && cargo test normalize_ extract_timestamps_from_normalized_text -- --nocapture
```

Expected: the new helper tests pass.

### Step 3: Commit

```bash
git add src-tauri/src/gemini/transcription.rs
git commit -m "feat: add shared Gemini timestamp normalization helpers"
```

---

## Task 2: Use shared helpers in the Gemini pipeline

**Files:**
- Modify: `src-tauri/src/gemini/client.rs`
- Modify: `src-tauri/src/gemini/transcription.rs`

The pipeline must keep `text` and `timestamps` synchronized at every stage.

### Step 1: Normalize in `client.rs` before structured extraction

In `parse_transcription_response`:

1. Read the raw model output into `raw_text`.
2. Normalize with no chunk-duration hint:

```rust
let text = crate::gemini::transcription::normalize_gemini_timestamps(raw_text, None);
```

3. Extract structured timestamps from the normalized text:

```rust
let timestamps = crate::gemini::transcription::extract_timestamps_from_text(&text);
```

4. Return `TranscriptionResponse { text, timestamps, ... }`

Then remove the duplicated private extraction logic in `client.rs` (`extract_timestamps` / `parse_timestamp_line`) or replace it with thin delegation to the shared helper. Do not leave two separate implementations with different parsing rules.

### Step 2: Re-normalize in `post_process` with chunk duration and rebuild final timestamps

In `TranscriptionEngine::post_process`:

1. Start from `response.text`
2. Normalize again, this time with the chunk duration:

```rust
let mut text = normalize_gemini_timestamps(&response.text, Some(chunk.duration));
```

3. Run `clean_transcription_text`
4. Re-extract timestamps from the normalized-and-cleaned text:

```rust
let extracted_timestamps = extract_timestamps_from_text(&text);
```

5. Use `extracted_timestamps` for `adjust_timestamps`, not `response.timestamps`

This second pass is required because:

- `client.rs` has no chunk-duration context for fully ambiguous `[00:12:00]`
- `post_process` does have chunk context
- the final `ChunkTranscription` must be built from one consistent normalized source of truth

### Step 3: Verification

Run:

```bash
cd src-tauri && cargo test
```

Expected:

1. Helper tests still pass
2. Existing transcription tests still pass
3. No code path uses stale pre-normalized timestamps after `post_process`

### Step 4: Commit

```bash
git add src-tauri/src/gemini/client.rs src-tauri/src/gemini/transcription.rs
git commit -m "feat: normalize Gemini timestamps before and after extraction"
```

---

## Task 3: Fix hardcoded 30s duration in `transcribe_segments`

**Files:**
- Modify: `src-tauri/src/commands.rs`

The current code hardcodes:

- `end_time = start_time + 30.0`
- `duration = 30.0`

That breaks chunk-relative timestamp interpretation for any segment that is not exactly 30 seconds long.

### Step 1: Replace the hardcoded duration with parsed `segment.duration`

Parse the duration string (format like `"1800.0s"`), but do not use `?` here. A parse failure should mark only that segment as failed and continue processing the rest.

Use this pattern inside the loop:

```rust
let duration = match segment.duration.trim_end_matches('s').parse::<f64>() {
    Ok(value) => value,
    Err(e) => {
        let error = format!("Invalid segment duration '{}': {}", segment.duration, e);
        log::warn!("Skipping segment {}: {}", index, error);
        failed_segments.push(FailedSegment { index, error });
        continue;
    }
};

let audio_chunk = crate::gemini::transcription::AudioChunk {
    path: PathBuf::from(&segment.path),
    index,
    start_time: segment.start_time,
    end_time: segment.start_time + duration,
    duration,
};
```

This keeps batch behavior consistent with the existing per-segment error handling. A bad duration string should not abort the entire `transcribe_segments` command.

### Step 2: Verification

Run:

```bash
cd src-tauri && cargo test
```

Expected: all tests still pass.

### Step 3: Commit

```bash
git add src-tauri/src/commands.rs
git commit -m "fix: use parsed segment duration in transcribe_segments"
```

---

## Task 4: Harden `merger.rs` for unambiguous Gemini colon-ms formats only

**Files:**
- Modify: `src-tauri/src/merger.rs`

This task is defense-in-depth for files not created through the main pipeline.

Scope is intentionally limited:

- Support unambiguous Gemini colon-ms forms in imported `.txt` files
- Preserve existing bracketed `HH:MM:SS`
- Do **not** reinterpret standalone ambiguous two-digit forms like `[00:12:00]` in the merger fallback, because those are indistinguishable from legacy bracketed `HH:MM:SS` without chunk context

The pipeline fix in Tasks 1-2 handles ambiguous two-digit Gemini timestamps before files are written, which is where the real bug must be solved.

### Step 1: Add tests to the existing `#[cfg(test)]` module

Add:

```rust
    #[test]
    fn test_parse_txt_gemini_colon_ms_3digit() {
        let m = default_merger();
        let content = "[01:12:600] Привет\n[02:30:100] Мир\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 2);
        assert!((segments[0].start_time - 72.6).abs() < 0.1, "got {}", segments[0].start_time);
        assert!((segments[1].start_time - 150.1).abs() < 0.1, "got {}", segments[1].start_time);
    }

    #[test]
    fn test_parse_txt_gemini_colon_ms_1digit() {
        let m = default_merger();
        let content = "[01:42:0] Текст\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 1);
        assert!((segments[0].start_time - 102.0).abs() < 0.1, "got {}", segments[0].start_time);
    }

    #[test]
    fn test_parse_txt_gemini_colon_ms_2digit_above_59() {
        let m = default_merger();
        let content = "[00:03:60] Текст\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 1);
        assert!((segments[0].start_time - 3.6).abs() < 0.1, "got {}", segments[0].start_time);
    }

    #[test]
    fn test_parse_txt_bracketed_hh_mm_ss_still_means_hh_mm_ss() {
        let m = default_merger();
        let content = "[00:00:05] Hello\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 1);
        assert!((segments[0].start_time - 5.0).abs() < 0.001, "got {}", segments[0].start_time);
    }
```

Run:

```bash
cd src-tauri && cargo test parse_txt_gemini parse_txt_bracketed_hh_mm_ss -- --nocapture
```

Expected: fail before the parser changes.

### Step 2: Change regex matching to branch by pattern index, not by `captures.len()`

The current `captures.len()` dispatch is too brittle once multiple timestamp formats have the same number of capture groups.

Refactor the parsing loop to iterate with `enumerate()`:

```rust
for (pattern_idx, regex) in regexes.iter().enumerate() {
    if let Some(captures) = regex.captures(line) {
        let parsed_time = match pattern_idx {
            // ...
        };
    }
}
```

### Step 3: Add explicit unambiguous Gemini patterns ahead of legacy bracketed HH:MM:SS

Use an ordered pattern list like:

1. Bracketed Gemini `MM:SS:ddd` (3-digit suffix)
2. Bracketed Gemini `MM:SS:d` (1-digit suffix)
3. Bracketed Gemini `MM:SS:dd` where `dd` is `60..99`
4. Existing bracketed `HH:MM:SS` / `HH:MM:SS.mmm`
5. Existing bracketed `MM:SS`
6. Existing unbracketed `HH:MM:SS(.mmm)`
7. Existing unbracketed `MM:SS`
8. Existing Whisper range format
9. Existing bracketed raw seconds `[123]`

Key rule:

- Unambiguous Gemini-only patterns convert to `MM:SS:ms`
- The legacy bracketed `HH:MM:SS` pattern remains intact and still handles `[00:00:05]`
- Standalone ambiguous `[00:12:00]` is intentionally left to the legacy branch in the merger fallback

### Step 4: Verification

Run:

```bash
cd src-tauri && cargo test -- --nocapture
```

Expected:

1. New merger Gemini tests pass
2. Existing tests for `[00:00:05]` behavior still pass
3. No regression in plain text parsing

### Step 5: Commit

```bash
git add src-tauri/src/merger.rs
git commit -m "feat: support unambiguous Gemini colon-ms timestamps in merger"
```

---

## Task 5: Run the full suite and verify behavior

### Step 1: Run tests

```bash
cd src-tauri && cargo test -- --nocapture
```

Expected: all tests pass, zero failures.

### Step 2: Run a compile check

```bash
cd src-tauri && cargo check
```

Expected: no new warnings related to the timestamp changes.

### Step 3: Manual behavior checklist

Before pushing, verify these exact outcomes:

1. A mixed Gemini response containing `[00:03:300]` and `[00:12:00]` is saved as canonical `[HH:MM:SS.mmm]`.
2. The final `ChunkTranscription.text` and `ChunkTranscription.timestamps` are derived from the same normalized text.
3. `transcribe_segments` no longer assumes 30-second chunks.
4. Imported fallback files still treat `[00:00:05]` as 5 seconds.

### Step 4: Final commit if any fixups are needed, then push

```bash
git push origin session3-platform-and-quality
```

User can then `git pull` on Mac and re-test with the real audio file.
