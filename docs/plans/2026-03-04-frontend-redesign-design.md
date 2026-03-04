# Frontend Redesign — Design Document

**Date:** 2026-03-04
**Status:** Approved

## Problem

Current UI has poor user flow: file selection is at the bottom, start button at the top.
Step-by-step mode doesn't work properly (can't re-run completed steps).
No feedback during transcription stage — user sees nothing after clicking start.

## Decisions

1. **Remove step-by-step mode** — only full pipeline (one button). Step-by-step can return later as a separate feature with proper per-stage file drop zones.
2. **Restructure page layout** — natural top-to-bottom flow.
3. **Add sticky progress footer** with animations.
4. **Add per-segment transcription progress** — requires backend event emission.

## New Page Structure (top to bottom)

### Block 1: File Input
- Drop zone + file info (name, duration, size)
- "Clear" button directly under drop zone
- FFmpeg status shown here

### Block 2: Pipeline Settings
- Single card with 3 collapsible accordion sections
- Each section shows summary of current values when collapsed
- Sections: Деление | Транскрипция | Экспорт
- All sections collapsed by default
- Multiple sections can be open simultaneously
- Settings persist via PersistService (already implemented)

#### Accordion: Деление файла
- Максимальная длительность сегмента (мин)
- Умное разделение (тишина)
- Summary: "30 мин, тишина: ✕"

#### Accordion: Транскрипция
- Модель Gemini
- Язык
- Включать таймкоды
- Определять спикеров
- Summary: "Flash 2.5, авто, ⏱ вкл"

#### Accordion: Экспорт
- Формат вывода
- Формат таймкодов
- Включить расширенную информацию
- Путь сохранения + имя файла
- Summary: ".txt, ЧЧ:ММ:СС"

### Block 3: Launch
- Two-column layout
- Left: Big "Запустить конвейер" button (disabled until file selected + API key saved)
- Right: API key input + Save/Remove buttons + status

### Execution Blocks (hidden until pipeline starts)
- Appear one by one as each stage begins
- Visual states: executing (blue left border + spinner) → completed (green border + checkmark) → error (red border + X)

#### Execution: Деление
- Progress bar with percentage
- Text: "Сегмент X из Y"
- After completion: list of created segments

#### Execution: Транскрипция
- Progress bar
- Text: "Получена транскрипция X из Y"
- Per-segment status list: ✅ done / 🔵 processing / ○ waiting
- **Backend change required:** emit `transcription-segment-progress` events from `commands.rs::transcribe_segments`

#### Execution: Объединение
- Brief progress indicator
- After completion: output file path + "Open folder" button

### Sticky Footer
- `position: fixed; bottom: 0`, ~60px height
- Semi-transparent background with backdrop-filter blur
- Hidden until pipeline starts, slides up with animation
- 3 stages connected by lines: Деление — Транскрипция — Объединение

#### Footer Stage States
| State | Visual |
|---|---|
| Pending | Grey dot, grey text |
| Executing | Blue pulsing dot (scale 1.0→1.4→1.0, ~1.5s), blue text |
| Completed | Green dot, green text, green line to the left |

#### Footer Animations
1. Active stage dot pulses blue with box-shadow glow
2. On completion: green wave fills the connector line left→right (CSS background-position keyframe)
3. Wave reaches next stage dot → it starts pulsing blue

## Code Impact

### Files to modify
- `src/index.html` — complete restructure
- `src/style.css` — new styles for accordion, footer, execution blocks, animations
- `src/main.ts` — remove step-by-step logic, add execution block management, footer state
- `src/components/PipelineControl.ts` — adapt to new DOM structure
- `src-tauri/src/commands.rs` — add `transcription-segment-progress` event emission

### Files to possibly remove/simplify
- Step-by-step button handlers in main.ts (startSplitting, transcribeAllSegments, transcribeSelectedSegments)
- Step enable/disable logic

### What stays unchanged
- PersistService, ApiKeyManager, ModelSelector
- All Rust backend logic except the event emission addition
- Security (SecureStorage, escapeHtml, CSP)
