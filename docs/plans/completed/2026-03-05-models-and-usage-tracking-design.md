# Models Update & Usage Tracking Design

## 1. Models

### Remove
- `gemini-2.0-flash` (deprecated)
- `gemini-2.0-flash-8b` (does not exist in docs)

### New model set

| Model ID | UI Name | Input text/audio (per 1M) | Output (per 1M) | Free tier |
|---|---|---|---|---|
| `gemini-2.5-flash-lite` | Gemini 2.5 Flash Lite | $0.10 / $0.30 | $0.40 | yes |
| `gemini-2.5-flash` | Gemini 2.5 Flash (recommended) | $0.30 / $1.00 | $2.50 | yes |
| `gemini-2.5-pro` | Gemini 2.5 Pro | $1.25 / approx | $10.00 | yes |
| `gemini-3.1-flash-lite-preview` | Gemini 3.1 Flash Lite (Preview) | $0.25 / $0.50 | $1.50 | yes |
| `gemini-3-flash-preview` | Gemini 3 Flash (Preview) | $0.50 / $1.00 | $3.00 | yes |
| `gemini-3.1-pro-preview` | Gemini 3.1 Pro (Preview) | $2.00 / approx | $12.00 | no |

Models without separate audio pricing: cost marked as approximate (text rate used).

Custom model option preserved with proper UI input and normalization.

### max_output_tokens
- 2.5+ and 3.x models: 65,536 (up from 16,384)

## 2. Custom Model

- Add "Custom model..." option to `<select>`
- Show `<input>` when selected for arbitrary model ID
- Backend normalization: `model-id` -> `models/{model-id}:generateContent`
- Remove silent fallback to Flash25 on unknown model — return error instead

## 3. Usage Data Contract (Rust <-> TS)

### New struct
```rust
struct UsageSummary {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
    estimated_cost_usd: f64,  // approximate
}
```

### Changes
- Add `usage_summary: Option<UsageSummary>` to `TranscribeSegmentsResponse` and `FullPipelineResponse`
- Add `tokens_used: Option<u32>` to `TranscriptionResult`
- New Tauri event `transcription-usage-update` emitted after each chunk with accumulated data

## 4. Cost Calculation

- Use audio input price where available, text input price otherwise
- Mark as approximate in UI: `~$0.015`
- Do NOT parse `promptTokensDetails` by modality — complexity without guaranteed accuracy

## 5. Dual Model Mapping

Both `commands.rs` and `orchestrator.rs:resolve_model()` must be updated in parallel.
Orchestrator tests are commented out — leave as-is but update the mapping.

## 6. Settings Migration

In `PersistService.ts`:
```typescript
const migrations: Record<string, string> = {
  'gemini-2.0-flash': 'gemini-2.5-flash',
  'gemini-2.0-flash-8b': 'gemini-2.5-flash-lite',
  'gemini-1.5-flash': 'gemini-2.5-flash',
};
```
If saved model is in migrations map — replace and re-save.

## 7. UI

### Model selector with optgroups
```html
<optgroup label="Stable">
  <option value="gemini-2.5-flash-lite">Gemini 2.5 Flash Lite</option>
  <option value="gemini-2.5-flash" selected>Gemini 2.5 Flash (recommended)</option>
  <option value="gemini-2.5-pro">Gemini 2.5 Pro</option>
</optgroup>
<optgroup label="Preview">
  <option value="gemini-3.1-flash-lite-preview">Gemini 3.1 Flash Lite (Preview)</option>
  <option value="gemini-3-flash-preview">Gemini 3 Flash (Preview)</option>
  <option value="gemini-3.1-pro-preview">Gemini 3.1 Pro (Preview)</option>
</optgroup>
<option value="custom">Custom model...</option>
```

### Live usage (below progress bar)
`Tokens: 12,450 | ~$0.004` — updated after each chunk via `transcription-usage-update` event.

### Final summary
`Tokens: 45,230 (prompt: 38,100 / completion: 7,130) | ~$0.015`
