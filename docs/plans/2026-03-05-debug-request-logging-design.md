# Debug Request/Response Logging

## Goal

During development, dump raw Gemini API requests and responses per chunk to a `pipeline/` folder for debugging.

## Decisions

- **Content**: Prompt + metadata only (base64 audio replaced with placeholder showing byte count)
- **Activation**: `#[cfg(debug_assertions)]` — compiled only in dev builds (`npm run tauri:dev`)
- **Format**: JSON, one file per chunk per direction (`chunk_NNN_request.json`, `chunk_NNN_response.json`)
- **Approach**: Direct logging inside `GeminiClient::transcribe_audio()` — minimal changes, closest to HTTP call

## Output Structure

```
<source_audio>_pipeline/
  chunk_001_request.json
  chunk_001_response.json
  chunk_002_request.json
  chunk_002_response.json
```

## Request JSON Shape

```json
{
  "url": "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent",
  "model": "gemini-2.5-flash",
  "contents": [{
    "role": "user",
    "parts": [
      { "text": "full prompt text..." },
      { "inline_data": { "mime_type": "audio/mpeg", "data": "<base64 audio, 4523871 bytes>" } }
    ]
  }],
  "generation_config": { "temperature": 0.2, "max_output_tokens": 16384 },
  "system_instruction": { "role": "user", "parts": [{ "text": "..." }] }
}
```

## Response JSON Shape

Full `GeminiResponse` as-is — candidates, text, usage_metadata, safety_ratings, finish_reason.

## Injection Point

`GeminiClient::transcribe_audio()` in `client.rs`:
1. Accepts `chunk_index` and `debug_dir` path
2. Before `.send()` — serializes request with audio data replaced
3. After `response.json()` — serializes full response
4. Writes both files to `debug_dir`
