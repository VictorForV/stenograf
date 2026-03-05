# Implementation Plan: Debug Request/Response Logging

Design: [2026-03-05-debug-request-logging-design.md](./2026-03-05-debug-request-logging-design.md)

## Steps

### Step 1: Add `Serialize` to response structs in `models.rs`

`GeminiResponse`, `Candidate`, `ResponseContent`, `ResponsePart`, `SafetyRating`, `UsageMetadata` currently only derive `Deserialize`. Add `Serialize` so we can dump them to JSON.

**File**: `src-tauri/src/gemini/models.rs`
**Changes**: Add `Serialize` to derive macros on lines 144, 152, 162, 170, 175, 181.

### Step 2: Add debug dump module `src-tauri/src/gemini/debug_dump.rs`

Create a small module (compiled only under `debug_assertions`) with:

```rust
#[cfg(debug_assertions)]
pub mod debug_dump {
    /// Create debug dir from source audio path: `<audio>_pipeline/`
    pub fn create_debug_dir(source_audio_path: &Path) -> Result<PathBuf>

    /// Dump request JSON with audio data replaced by placeholder
    pub fn dump_request(dir: &Path, chunk_index: usize, request: &GeminiRequest, url: &str) -> Result<()>

    /// Dump raw response JSON
    pub fn dump_response(dir: &Path, chunk_index: usize, response: &GeminiResponse) -> Result<()>
}
```

The request dumper will clone `GeminiRequest`, replace `InlineData.data` with `"<base64 audio, N bytes>"`, then serialize to pretty JSON.

### Step 3: Add `debug_dir` and `chunk_index` to `transcribe_audio` and `transcribe_with_retry`

**File**: `src-tauri/src/gemini/client.rs`

Add parameters:
- `chunk_index: usize`
- `debug_dir: Option<&Path>` (only used in debug builds)

In `transcribe_audio`:
- After building `gemini_request` (line 126): call `debug_dump::dump_request()`
- After deserializing `gemini_response` (line 149): call `debug_dump::dump_response()`
- Both calls wrapped in `#[cfg(debug_assertions)]`

In `transcribe_with_retry`:
- Pass through `chunk_index` and `debug_dir` to `transcribe_audio`

### Step 4: Thread `debug_dir` and `chunk_index` through callers

Two call sites to update:

1. **`TranscriptionEngine::process_chunk`** (`transcription.rs:311`)
   - Add `chunk_index` from `chunk.index`
   - Add `debug_dir: Option<PathBuf>` field to `TranscriptionEngine` (set during construction)
   - Pass both to `transcribe_with_retry`

2. **`transcribe_segments`** in `commands.rs:872`
   - Same: pass `chunk.index` and `debug_dir`
   - Compute `debug_dir` from source audio path at the top of the pipeline

3. **`TranscriptionPipeline::execute`** in `orchestrator.rs:416`
   - Same pattern

### Step 5: Compute and create `debug_dir` at pipeline entry points

**File**: `src-tauri/src/commands.rs`

In `run_full_transcription_pipeline` (the main entry point):
- Under `#[cfg(debug_assertions)]`: compute `debug_dir = <source_audio_stem>_pipeline/`
- Create the directory
- Pass it down through `transcribe_segments` → `TranscriptionEngine`

## Files Changed

| File | Change |
|------|--------|
| `src-tauri/src/gemini/models.rs` | Add `Serialize` to response types |
| `src-tauri/src/gemini/debug_dump.rs` | **New** — debug dump functions |
| `src-tauri/src/gemini/mod.rs` | Register `debug_dump` module |
| `src-tauri/src/gemini/client.rs` | Add debug dump calls in `transcribe_audio` |
| `src-tauri/src/gemini/transcription.rs` | Add `debug_dir` field, pass through |
| `src-tauri/src/commands.rs` | Compute debug_dir, pass to engine |
| `src-tauri/src/pipeline/orchestrator.rs` | Pass debug_dir through pipeline path |

## Testing

- `cargo test` — ensure Serialize addition doesn't break existing tests
- Manual: run `npm run tauri:dev`, transcribe a file, verify `*_pipeline/` folder appears with JSON files
