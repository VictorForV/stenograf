# Session 3: Platform Fixes, Performance, and Code Quality

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Fix FFmpeg cross-platform issues, replace blocking sync I/O with async, clean up dead code, update CI, and fix remaining medium/low issues.

**Architecture:** FFmpeg fixes are the most complex (need tar.xz support on Linux, `where` on Windows). Blocking I/O fix is mechanical (replace `std::process::Command` with `tokio::process::Command`). Dead code removal is straightforward deletion. CI updates are config-only.

**Tech Stack:** Rust (backend), GitHub Actions YAML, TOML config

**Prerequisite:** Sessions 1 and 2 should be completed first.

---

### Task 1: Fix FFmpeg PATH detection on Windows — use `where` instead of `which`

**Files:**
- Modify: `src-tauri/src/ffmpeg.rs:89-101`

**Step 1: Fix find_system_ffmpeg**

Find `find_system_ffmpeg` around line 89:
```rust
fn find_system_ffmpeg(&self) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let command = "ffmpeg.exe";
    #[cfg(not(target_os = "windows"))]
    let command = "ffmpeg";

    if let Ok(output) = Command::new("which").arg(command).output() {
```

Replace the `which` call with platform-specific logic:

```rust
fn find_system_ffmpeg(&self) -> Option<PathBuf> {
    // Try PATH lookup using the correct OS tool
    #[cfg(target_os = "windows")]
    let probe_result = Command::new("where").arg("ffmpeg.exe").output();
    #[cfg(not(target_os = "windows"))]
    let probe_result = Command::new("which").arg("ffmpeg").output();

    if let Ok(output) = probe_result {
        if output.status.success() {
            let path_str = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !path_str.is_empty() {
                let path = PathBuf::from(&path_str);
                if path.exists() {
                    return Some(path);
                }
            }
        }
    }

    // Fallback to common paths...
```

Keep the existing fallback path logic after this block.

**Step 2: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 3: Commit**

```bash
git add src-tauri/src/ffmpeg.rs
git commit -m "fix: use 'where' on Windows instead of 'which' for FFmpeg detection"
```

---

### Task 2: Fix FFmpeg download for Linux — add tar.xz extraction

**Files:**
- Modify: `src-tauri/Cargo.toml` (add `tar` and `xz2` dependencies)
- Modify: `src-tauri/src/ffmpeg.rs:181` (archive filename)
- Modify: `src-tauri/src/ffmpeg.rs:251-279` (extract_ffmpeg)

**Step 1: Add tar and xz2 dependencies**

In `src-tauri/Cargo.toml`, add in the `[dependencies]` section:
```toml
tar = "0.4"
flate2 = "1.0"
xz2 = "0.1"
```

**Step 2: Fix archive filename to match platform**

Find around line 181 where the archive path is set:
```rust
let archive_path = ffmpeg_dir.join("ffmpeg.zip");
```

Replace with:
```rust
#[cfg(target_os = "linux")]
let archive_path = ffmpeg_dir.join("ffmpeg.tar.xz");
#[cfg(not(target_os = "linux"))]
let archive_path = ffmpeg_dir.join("ffmpeg.zip");
```

**Step 3: Add platform-specific extraction logic**

Replace `extract_ffmpeg` (lines 251-279) with:

```rust
async fn extract_ffmpeg(&self, archive_path: &Path) -> Result<()> {
    let ffmpeg_dir = archive_path.parent()
        .ok_or_else(|| anyhow!("Invalid archive path"))?
        .to_path_buf();

    #[cfg(target_os = "linux")]
    {
        use std::io::BufReader;
        use xz2::read::XzDecoder;
        use tar::Archive;

        let file = std::fs::File::open(archive_path)?;
        let decoder = XzDecoder::new(BufReader::new(file));
        let mut archive = Archive::new(decoder);

        for entry in archive.entries()? {
            let mut entry = entry?;
            let path = entry.path()?.to_path_buf();
            // Look for the ffmpeg binary inside the archive
            if let Some(name) = path.file_name() {
                if name == "ffmpeg" {
                    let output_path = ffmpeg_dir.join("ffmpeg");
                    entry.unpack(&output_path)?;
                    // Make executable
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(
                            &output_path,
                            std::fs::Permissions::from_mode(0o755),
                        )?;
                    }
                    return Ok(());
                }
            }
        }
        Err(anyhow!("ffmpeg binary not found in archive"))
    }

    #[cfg(not(target_os = "linux"))]
    {
        let file = std::fs::File::open(archive_path)?;
        let mut archive = zip::ZipArchive::new(file)?;

        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            let name = file.mangled_name();
            if let Some(fname) = name.file_name() {
                let fname_str = fname.to_string_lossy();
                #[cfg(target_os = "windows")]
                let is_ffmpeg = fname_str == "ffmpeg.exe";
                #[cfg(target_os = "macos")]
                let is_ffmpeg = fname_str == "ffmpeg";

                if is_ffmpeg {
                    let output_path = ffmpeg_dir.join(fname);
                    let mut outfile = std::fs::File::create(&output_path)?;
                    std::io::copy(&mut file, &mut outfile)?;

                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(
                            &output_path,
                            std::fs::Permissions::from_mode(0o755),
                        )?;
                    }
                    return Ok(());
                }
            }
        }
        Err(anyhow!("ffmpeg binary not found in archive"))
    }
}
```

**Step 4: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 5: Commit**

```bash
git add src-tauri/Cargo.toml src-tauri/src/ffmpeg.rs
git commit -m "fix: support tar.xz extraction for Linux FFmpeg download

Linux FFmpeg download is .tar.xz but only ZIP extraction was
implemented. Added tar+xz2 crates for Linux, kept ZIP for Windows/macOS."
```

---

### Task 3: Replace blocking `std::process::Command` with `tokio::process::Command`

**Files:**
- Modify: `src-tauri/src/audio.rs` (all Command::new calls)
- Modify: `src-tauri/src/ffmpeg.rs` (all Command::new calls in async fns)

**Step 1: Update imports in audio.rs**

At the top of `src-tauri/src/audio.rs`, find:
```rust
use std::process::Command;
```

Replace with:
```rust
use tokio::process::Command;
```

Then find every `.output()?` call and replace with `.output().await?`. The main locations are:
- The `split_by_time` / `split_by_time_to_directory` methods (FFmpeg command execution)
- The `split_by_silence` / `split_by_silence_to_directory` methods
- Any `detect_silence` calls

Each `let output = cmd.output()?;` becomes `let output = cmd.output().await?;`

These methods need to be `async fn` if they aren't already. Check each method signature and add `async` where needed.

**Step 2: Update imports in ffmpeg.rs**

In `src-tauri/src/ffmpeg.rs`, find all uses of `std::process::Command` in async functions. Replace with `tokio::process::Command` and add `.await` to `.output()` calls.

Key locations:
- `find_system_ffmpeg` — this one is `fn` not `async fn`. Either make it async or keep it sync since it's a quick probe.
- `get_file_info` — async function, replace Command
- `get_file_info_alternative` — async function, replace Command
- `extract_ffmpeg` — async function, but the blocking `std::fs::File::open` + `std::io::copy` should be wrapped in `tokio::task::spawn_blocking` or replaced with `tokio::fs`

For `find_system_ffmpeg`, since it's called during initialization and runs fast, it's acceptable to keep sync. Add a comment:
```rust
// Sync is OK here — just a quick PATH probe, not a long-running process
```

For all other async functions, replace:
```rust
use std::process::Command;
// ...
let output = cmd.output()?;
```
with:
```rust
use tokio::process::Command;
// ...
let output = cmd.output().await?;
```

**Step 3: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 4: Commit**

```bash
git add src-tauri/src/audio.rs src-tauri/src/ffmpeg.rs
git commit -m "fix: use tokio::process::Command to avoid blocking async runtime

std::process::Command blocks Tokio worker threads for the entire
duration of FFmpeg execution (minutes for large files). Replaced
with async tokio::process::Command in all async functions."
```

---

### Task 4: Fix `get_file_info` — remove `-v error` that suppresses duration

**Files:**
- Modify: `src-tauri/src/ffmpeg.rs:295-307`

**Step 1: Fix the ffprobe-style command**

Find `get_file_info` around line 295. The issue is `-v error` suppresses the duration output line.

Replace the command args. Instead of processing the file with `-f null -`, just use ffmpeg's metadata reader:

```rust
pub async fn get_file_info(&self, file_path: &str) -> Result<FileInfo> {
    let ffmpeg_path = self.get_ffmpeg_path()
        .ok_or_else(|| anyhow!("FFmpeg not available"))?;

    let mut cmd = Command::new(&ffmpeg_path);
    cmd.args(["-i", file_path, "-hide_banner"]);

    let output = cmd.output().await?;

    // ffmpeg -i without output format exits with error code 1, but prints
    // metadata (including Duration) to stderr — this is expected behavior
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Parse duration from stderr
    let duration = self.parse_duration_from_output(&stderr)?;
    // ... rest of the parsing
```

**Step 2: Commit**

```bash
git add src-tauri/src/ffmpeg.rs
git commit -m "fix: remove -v error flag that suppressed duration output in get_file_info"
```

---

### Task 5: Remove dead code — `GeminiAuth`, `KeyringManager`, `TempFileCleanup`

**Files:**
- Modify: `src-tauri/src/gemini/auth.rs` (remove or mark as dead)
- Modify: `src-tauri/src/security/keyring.rs` (remove or mark as dead)
- Modify: `src-tauri/src/storage/cleanup.rs` (review, remove unused structs)

**Step 1: Remove `GeminiAuth` — entirely unused**

`auth.rs` contains `GeminiAuth` which is never imported or used. The client holds the API key directly.

Either delete the file content and leave a stub:
```rust
// Auth functionality integrated directly into GeminiClient.
// See security/encryption.rs for API key storage.
```

Or remove it from `mod.rs` if it's declared there. Check `src-tauri/src/gemini/mod.rs` — if `mod auth;` is declared, remove it (or keep the file empty to avoid compile errors).

**Step 2: Remove `KeyringManager` — duplicates SecureStorage**

`keyring.rs` has a complete `KeyringManager` that is never used. `SecureStorage` in `encryption.rs` handles the same functionality.

Same approach: clean up the file or remove the `mod keyring;` declaration from `security/mod.rs`.

**Step 3: Review `TempFileCleanup` in cleanup.rs**

If `TempFileCleanup` is never instantiated, remove the struct and its `Drop` impl.

**Step 4: Remove duplicate `validate_api_key_format`**

The regex `r"^[A-Za-z0-9\-_]{30,50}$"` exists in both `encryption.rs` and `auth.rs`. Since `auth.rs` is being removed, this resolves itself.

**Step 5: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 6: Commit**

```bash
git add src-tauri/src/gemini/ src-tauri/src/security/ src-tauri/src/storage/
git commit -m "chore: remove dead code — GeminiAuth, KeyringManager, unused structs"
```

---

### Task 6: Eliminate code duplication in `audio.rs`

**Files:**
- Modify: `src-tauri/src/audio.rs`

**Context:** `split_by_time` and `split_by_time_to_directory` are near-identical (~40 lines each). Same for `split_by_silence`/`split_by_silence_to_directory` (~90 lines each). Total ~250 lines of duplication.

**Step 1: Make `split_by_time` accept output_dir parameter**

Both variants already take `output_dir: &Path`. The `_to_directory` variants just take a differently-sourced directory. Consolidate by removing the `_to_directory` variants and updating callers to pass the correct directory.

Find callers of `split_by_time_to_directory` and `split_by_silence_to_directory` (likely in `process_audio_file_to_directory` or `orchestrator.rs`) and change them to call the base methods instead.

**Step 2: Delete the `_to_directory` methods**

Remove `split_by_time_to_directory` and `split_by_silence_to_directory` entirely.

**Step 3: Verify it compiles**

Run: `cd src-tauri && cargo check`

**Step 4: Commit**

```bash
git add src-tauri/src/audio.rs
git commit -m "refactor: remove duplicated split_by_*_to_directory methods in audio.rs

Both pairs were functionally identical. Callers now pass the target
directory to the base split_by_time/split_by_silence methods."
```

---

### Task 7: Update CI — add PR/main triggers and fix security gates

**Files:**
- Modify: `.github/workflows/build.yml:3-5` (add triggers)
- Modify: `.github/workflows/build.yml:18` (update ubuntu runner)
- Modify: `.github/workflows/security.yml:37,42` (remove `|| echo`)

**Step 1: Add PR and main branch triggers to build.yml**

Find lines 3-5:
```yaml
on:
  push:
    tags: [ 'v*' ]
```

Replace with:
```yaml
on:
  push:
    branches: [ main ]
    tags: [ 'v*' ]
  pull_request:
    branches: [ main ]
```

**Step 2: Update ubuntu runner**

Find line 18:
```yaml
platform: [macos-latest, ubuntu-20.04, windows-latest]
```

Replace with:
```yaml
platform: [macos-latest, ubuntu-22.04, windows-latest]
```

**Step 3: Conditionally skip release creation for non-tag builds**

In the build job, find the tauri-action step and add a condition for release creation. Add an `if` condition so the release artifact upload only happens on tags:

```yaml
- uses: tauri-apps/tauri-action@v0
  # Only create release on tags
  if: startsWith(github.ref, 'refs/tags/')
  with:
    tagName: ${{ github.ref_name }}
    # ...
```

For non-tag builds, add a simple build-only step before it:
```yaml
- name: Build (non-release)
  if: "!startsWith(github.ref, 'refs/tags/')"
  run: npm run tauri:build
```

**Step 4: Remove `|| echo` from security.yml**

Find lines 37 and 42:
```yaml
cd src-tauri && cargo audit || echo "Audit completed with warnings"
cd src-tauri && cargo deny check --hide-inclusion-graph || echo "Security check completed with warnings"
```

Replace with:
```yaml
cd src-tauri && cargo audit
cd src-tauri && cargo deny check --hide-inclusion-graph
```

**Step 5: Commit**

```bash
git add .github/workflows/build.yml .github/workflows/security.yml
git commit -m "ci: add PR/main triggers, fix ubuntu runner, enforce security checks

- Build now runs on PR and main push, not just release tags
- Ubuntu 20.04 (EOL) replaced with 22.04
- cargo audit/deny failures no longer silently pass"
```

---

### Task 8: Fix `deny.toml` — deny wildcards

**Files:**
- Modify: `src-tauri/deny.toml:28`

**Step 1: Change wildcards setting**

Find line 28:
```toml
wildcards = "allow"
```

Replace with:
```toml
wildcards = "deny"
```

**Step 2: Verify no wildcard deps exist**

Run: `cd src-tauri && cargo deny check bans`

If any wildcard deps are flagged, fix them in `Cargo.toml` by adding explicit version ranges.

**Step 3: Commit**

```bash
git add src-tauri/deny.toml
git commit -m "ci: deny wildcard version requirements in cargo-deny config"
```

---

### Task 9: Fix Tauri v1/v2 dependency mismatch — remove unused plugin-store

**Files:**
- Modify: `package.json`

**Context:** `@tauri-apps/plugin-store@^2.4.0` is a Tauri v2 package incompatible with the v1 API. `PersistService` uses `localStorage`, not the store plugin. The dependency is unused.

**Step 1: Remove the incompatible dependency**

Find in `package.json`:
```json
"@tauri-apps/plugin-store": "^2.4.0"
```

Remove this line.

**Step 2: Reinstall dependencies**

Run: `npm install`

**Step 3: Verify no imports of plugin-store exist**

Search for `@tauri-apps/plugin-store` in all `src/` files. There should be none.

**Step 4: Commit**

```bash
git add package.json package-lock.json
git commit -m "fix: remove incompatible @tauri-apps/plugin-store v2 (Tauri v1 project)"
```

---

## Verification Checklist

After all tasks:
1. `cd src-tauri && cargo check` — Rust compiles with no warnings
2. `npx tsc --noEmit` — TypeScript compiles
3. `npm run tauri:dev` — App starts
4. On Windows: verify FFmpeg is found if installed via PATH
5. CI: push a test branch and verify build runs and security checks enforce
6. Large file test: verify app doesn't freeze during FFmpeg processing (async I/O)
