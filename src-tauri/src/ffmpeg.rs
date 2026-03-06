use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use reqwest;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::Window;
use tokio::fs;
use tokio::io::AsyncWriteExt;
use tokio::process::Command as TokioCommand;
#[cfg(not(target_os = "linux"))]
use zip::ZipArchive;

pub struct FFmpegManager {
    ffmpeg_path: PathBuf,
    app_data_dir: PathBuf,
}

impl FFmpegManager {
    pub fn new() -> Result<Self> {
        let app_data_dir = get_app_data_dir()?;
        let ffmpeg_dir = app_data_dir.join("ffmpeg");

        #[cfg(target_os = "windows")]
        let ffmpeg_path = ffmpeg_dir.join("ffmpeg.exe");
        #[cfg(not(target_os = "windows"))]
        let ffmpeg_path = ffmpeg_dir.join("ffmpeg");

        Ok(Self {
            ffmpeg_path,
            app_data_dir,
        })
    }

    pub async fn ensure_ffmpeg_available(&self) -> Result<()> {
        self.ensure_ffmpeg_available_with_progress(None).await
    }

    pub async fn ensure_ffmpeg_available_with_progress(
        &self,
        window: Option<Window>,
    ) -> Result<()> {
        if self.is_ffmpeg_available().await {
            return Ok(());
        }

        // Try to find system FFmpeg first
        if self.find_system_ffmpeg().is_some() {
            return Ok(());
        }

        // Download and install FFmpeg
        self.download_ffmpeg_internal(window).await?;
        Ok(())
    }

    pub async fn is_ffmpeg_available(&self) -> bool {
        if self.ffmpeg_path.exists() {
            return self.test_ffmpeg(&self.ffmpeg_path).await;
        }

        if let Some(system_path) = self.find_system_ffmpeg() {
            return self.test_ffmpeg(&system_path).await;
        }

        false
    }

    pub fn get_ffmpeg_path(&self) -> Result<PathBuf> {
        if self.ffmpeg_path.exists() {
            return Ok(self.ffmpeg_path.clone());
        }

        if let Some(system_path) = self.find_system_ffmpeg() {
            return Ok(system_path);
        }

        Err(anyhow!("FFmpeg not found"))
    }

    // Sync is OK here — just a quick PATH probe, not a long-running process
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

        // Check common installation paths
        #[cfg(target_os = "windows")]
        let common_paths = vec![
            PathBuf::from("C:\\Program Files\\ffmpeg\\bin\\ffmpeg.exe"),
            PathBuf::from("C:\\ffmpeg\\bin\\ffmpeg.exe"),
        ];

        #[cfg(target_os = "macos")]
        let common_paths = vec![
            PathBuf::from("/usr/local/bin/ffmpeg"),
            PathBuf::from("/opt/homebrew/bin/ffmpeg"),
            PathBuf::from("/usr/bin/ffmpeg"),
        ];

        #[cfg(target_os = "linux")]
        let common_paths = vec![
            PathBuf::from("/usr/bin/ffmpeg"),
            PathBuf::from("/usr/local/bin/ffmpeg"),
        ];

        for path in common_paths {
            if path.exists() {
                return Some(path);
            }
        }

        None
    }

    async fn test_ffmpeg(&self, path: &Path) -> bool {
        let mut cmd = TokioCommand::new(path);
        cmd.arg("-version");

        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW

        match cmd.output().await {
            Ok(output) => output.status.success(),
            Err(_) => false,
        }
    }

    async fn download_ffmpeg_internal(&self, window: Option<Window>) -> Result<()> {
        let download_url = self.get_download_url();
        let ffmpeg_dir = self
            .ffmpeg_path
            .parent()
            .ok_or_else(|| anyhow!("ffmpeg_path has no parent directory"))?;

        // Create directory
        fs::create_dir_all(ffmpeg_dir).await?;

        // Emit initial progress
        if let Some(ref w) = window {
            let _ = w.emit(
                "ffmpeg-download-progress",
                serde_json::json!({
                    "progress": 0,
                    "message": "Начинаем скачивание FFmpeg..."
                }),
            );
        }

        // Download FFmpeg with progress
        println!("Downloading FFmpeg from: {}", download_url);
        let response = reqwest::get(&download_url).await?;

        if !response.status().is_success() {
            return Err(anyhow!(
                "Failed to download FFmpeg: HTTP {}",
                response.status()
            ));
        }

        let total_size = response.content_length().unwrap_or(0);
        let mut downloaded = 0u64;
        let mut stream = response.bytes_stream();

        #[cfg(target_os = "linux")]
        let archive_path = ffmpeg_dir.join("ffmpeg.tar.xz");
        #[cfg(not(target_os = "linux"))]
        let archive_path = ffmpeg_dir.join("ffmpeg.zip");
        let mut file = fs::File::create(&archive_path).await?;

        while let Some(chunk_result) = stream.next().await {
            let chunk = chunk_result?;
            file.write_all(&chunk).await?;

            downloaded += chunk.len() as u64;

            if let Some(ref w) = window {
                let progress = if total_size > 0 {
                    (downloaded as f32 / total_size as f32 * 90.0) as u32 // 90% for download, 10% for extraction
                } else {
                    45 // If we can't determine size, just show 45%
                };

                let _ = w.emit("ffmpeg-download-progress", serde_json::json!({
                    "progress": progress,
                    "message": format!("Скачано: {}/{}", format_bytes(downloaded), 
                                     if total_size > 0 { format_bytes(total_size) } else { "неизвестно".to_string() })
                }));
            }
        }

        file.sync_all().await?;
        drop(file);

        // Emit extraction progress
        if let Some(ref w) = window {
            let _ = w.emit(
                "ffmpeg-download-progress",
                serde_json::json!({
                    "progress": 90,
                    "message": "Извлекаем FFmpeg из архива..."
                }),
            );
        }

        // Extract zip
        self.extract_ffmpeg(&archive_path).await?;

        // Clean up zip file
        fs::remove_file(archive_path).await?;

        // Emit completion
        if let Some(ref w) = window {
            let _ = w.emit(
                "ffmpeg-download-progress",
                serde_json::json!({
                    "progress": 100,
                    "message": "FFmpeg успешно установлен!"
                }),
            );
        }

        println!("FFmpeg installed successfully");
        Ok(())
    }

    fn get_download_url(&self) -> String {
        #[cfg(target_os = "windows")]
        return "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip".to_string();

        #[cfg(target_os = "macos")]
        return "https://evermeet.cx/ffmpeg/ffmpeg-6.0.zip".to_string();

        #[cfg(target_os = "linux")]
        return "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz".to_string();
    }

    async fn extract_ffmpeg(&self, archive_path: &Path) -> Result<()> {
        let archive_path = archive_path.to_owned();
        let ffmpeg_path = self.ffmpeg_path.clone();

        tokio::task::spawn_blocking(move || {
            Self::extract_ffmpeg_blocking(&archive_path, &ffmpeg_path)
        })
        .await
        .map_err(|e| anyhow!("Extract task failed: {}", e))?
    }

    fn extract_ffmpeg_blocking(archive_path: &Path, ffmpeg_path: &Path) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            use std::io::BufReader;
            use tar::Archive;
            use xz2::read::XzDecoder;

            let file = std::fs::File::open(archive_path)?;
            let decoder = XzDecoder::new(BufReader::new(file));
            let mut archive = Archive::new(decoder);

            for entry in archive.entries()? {
                let mut entry = entry?;
                let path = entry.path()?.to_path_buf();
                if let Some(name) = path.file_name() {
                    if name == "ffmpeg" {
                        entry.unpack(ffmpeg_path)?;
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            std::fs::set_permissions(
                                ffmpeg_path,
                                std::fs::Permissions::from_mode(0o755),
                            )?;
                        }
                        return Ok(());
                    }
                }
            }
            return Err(anyhow!("ffmpeg binary not found in tar.xz archive"));
        }

        #[cfg(not(target_os = "linux"))]
        {
            let file = std::fs::File::open(archive_path)?;
            let mut archive = ZipArchive::new(file)?;

            for i in 0..archive.len() {
                let mut file = archive.by_index(i)?;
                let file_path = file.mangled_name();

                if file_path.file_name().unwrap_or_default() == "ffmpeg"
                    || file_path.file_name().unwrap_or_default() == "ffmpeg.exe"
                {
                    let target_path = ffmpeg_path;
                    let mut target_file = std::fs::File::create(target_path)?;
                    std::io::copy(&mut file, &mut target_file)?;

                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let mut perms = std::fs::metadata(target_path)?.permissions();
                        perms.set_mode(0o755);
                        std::fs::set_permissions(target_path, perms)?;
                    }

                    return Ok(());
                }
            }

            Err(anyhow!("ffmpeg binary not found in zip archive"))
        }
    }

    pub async fn get_file_info(&self, file_path: &str) -> Result<(String, f64)> {
        // First ensure FFmpeg is available
        self.ensure_ffmpeg_available().await?;

        let ffmpeg_path = self.get_ffmpeg_path()?;

        println!("Using FFmpeg at: {:?}", ffmpeg_path);
        println!("Getting info for file: {}", file_path);

        // Check if file exists first
        if !std::path::Path::new(file_path).exists() {
            return Err(anyhow!("File does not exist: {}", file_path));
        }

        let mut cmd = TokioCommand::new(&ffmpeg_path);
        cmd.args(["-i", file_path, "-hide_banner"]);

        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW

        let output = cmd.output().await?;

        // FFmpeg outputs file info to stderr; when called with just -i and no output,
        // it exits with error status but still prints metadata including Duration to stderr.
        let stderr_str = String::from_utf8_lossy(&output.stderr);
        let stdout_str = String::from_utf8_lossy(&output.stdout);
        let combined_output = format!("{}\n{}", stderr_str, stdout_str);

        println!("FFmpeg stderr: {}", stderr_str);
        println!("FFmpeg stdout: {}", stdout_str);

        // Parse duration from the Duration line in either output
        let duration = if let Some(d) = parse_duration_from_output(&combined_output) {
            println!("Parsed duration: {} seconds", d);
            d
        } else {
            println!("No Duration line found in output");
            // Try alternative approach: run FFmpeg with -hide_banner for cleaner output
            match self.get_file_info_alternative(file_path).await {
                Ok(d) if d > 0.0 => d,
                _ => return Err(anyhow!("Could not determine file duration")),
            }
        };

        Ok((format_duration(duration), duration))
    }

    async fn get_file_info_alternative(&self, file_path: &str) -> Result<f64> {
        let ffmpeg_path = self.get_ffmpeg_path()?;

        println!("Trying alternative approach with -hide_banner");
        let mut cmd = TokioCommand::new(&ffmpeg_path);
        cmd.args(["-hide_banner", "-i", file_path, "-f", "null", "-"]);

        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW

        let output = cmd.output().await?;

        let stderr_str = String::from_utf8_lossy(&output.stderr);
        println!("Alternative FFmpeg output: {}", stderr_str);

        parse_duration_from_output(&stderr_str)
            .ok_or_else(|| anyhow!("Could not parse duration from alternative FFmpeg output"))
    }
}

fn parse_duration_from_output(output: &str) -> Option<f64> {
    let duration_line = output
        .lines()
        .find(|line| line.trim().starts_with("Duration:"))?;
    let duration_part = duration_line.split("Duration:").nth(1)?;
    let time_part = duration_part.split(',').next()?.trim();
    parse_duration_string(time_part).ok()
}

fn parse_duration_string(duration_str: &str) -> Result<f64> {
    // Parse duration in format HH:MM:SS.sss
    let parts: Vec<&str> = duration_str.split(':').collect();
    if parts.len() != 3 {
        return Err(anyhow!("Invalid duration format"));
    }

    let hours: f64 = parts[0].parse()?;
    let minutes: f64 = parts[1].parse()?;
    let seconds: f64 = parts[2].parse()?;

    Ok(hours * 3600.0 + minutes * 60.0 + seconds)
}

fn get_app_data_dir() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let base = PathBuf::from(appdata);
            let new_dir = base.join("Stenograf");
            let old_dir = base.join("TranscriptionAssistant");
            migrate_app_data_dir(&old_dir, &new_dir);
            return Ok(new_dir);
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let base = PathBuf::from(home).join("Library").join("Application Support");
            let new_dir = base.join("Stenograf");
            let old_dir = base.join("TranscriptionAssistant");
            migrate_app_data_dir(&old_dir, &new_dir);
            return Ok(new_dir);
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let base = PathBuf::from(home).join(".config");
            let new_dir = base.join("stenograf");
            let old_dir = base.join("transcription-assistant");
            migrate_app_data_dir(&old_dir, &new_dir);
            return Ok(new_dir);
        }
    }

    Err(anyhow!("Could not determine app data directory"))
}

/// Migrate app data from old directory name to new one (one-time).
fn migrate_app_data_dir(old_dir: &Path, new_dir: &Path) {
    if new_dir.exists() || !old_dir.exists() {
        return;
    }
    if let Err(e) = std::fs::rename(old_dir, new_dir) {
        eprintln!("Failed to migrate app data from {:?} to {:?}: {}", old_dir, new_dir, e);
    }
}

fn format_duration(seconds: f64) -> String {
    let total_seconds = seconds as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;

    if hours > 0 {
        format!("{}:{:02}:{:02}", hours, minutes, secs)
    } else {
        format!("{}:{:02}", minutes, secs)
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB"];
    const THRESHOLD: u64 = 1024;

    if bytes == 0 {
        return "0 B".to_string();
    }

    let mut size = bytes as f64;
    let mut unit_index = 0;

    while size >= THRESHOLD as f64 && unit_index < UNITS.len() - 1 {
        size /= THRESHOLD as f64;
        unit_index += 1;
    }

    format!("{:.1} {}", size, UNITS[unit_index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_duration_string_valid() {
        assert!((parse_duration_string("01:23:45.67").unwrap() - 5025.67).abs() < 0.01);
        assert!((parse_duration_string("00:00:00.00").unwrap() - 0.0).abs() < 0.01);
        assert!((parse_duration_string("00:01:30.50").unwrap() - 90.5).abs() < 0.01);
        assert!((parse_duration_string("02:00:00.00").unwrap() - 7200.0).abs() < 0.01);
    }

    #[test]
    fn test_parse_duration_string_invalid() {
        assert!(parse_duration_string("invalid").is_err());
        assert!(parse_duration_string("00:00").is_err());
        assert!(parse_duration_string("").is_err());
    }

    #[test]
    fn test_parse_duration_from_output_typical_ffmpeg_stderr() {
        let output = "\
Input #0, mp3, from '/tmp/test.mp3':
  Metadata:
    encoder         : Lavf58.29.100
  Duration: 00:03:45.21, start: 0.025057, bitrate: 128 kb/s
  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 128 kb/s";
        let duration = parse_duration_from_output(output).unwrap();
        assert!((duration - 225.21).abs() < 0.01);
    }

    #[test]
    fn test_parse_duration_from_output_no_duration_line() {
        let output = "ffmpeg version 6.0\nsome other output\n";
        assert!(parse_duration_from_output(output).is_none());
    }

    #[test]
    fn test_parse_duration_from_output_duration_with_n_a() {
        // Some streams show N/A duration — make sure we handle it gracefully
        let output = "  Duration: N/A, bitrate: N/A";
        assert!(parse_duration_from_output(output).is_none());
    }

    #[test]
    fn test_format_duration_with_hours() {
        assert_eq!(format_duration(3661.0), "1:01:01");
        assert_eq!(format_duration(7200.0), "2:00:00");
    }

    #[test]
    fn test_format_duration_without_hours() {
        assert_eq!(format_duration(90.0), "1:30");
        assert_eq!(format_duration(0.0), "0:00");
        assert_eq!(format_duration(59.0), "0:59");
    }

    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512.0 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1048576), "1.0 MB");
        assert_eq!(format_bytes(1073741824), "1.0 GB");
    }
}
