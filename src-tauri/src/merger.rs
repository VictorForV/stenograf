use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionSegment {
    pub start_time: f64,
    pub end_time: Option<f64>,
    pub text: String,
    pub file_index: usize,
    pub original_filename: String,
}

#[derive(Debug, Clone)]
pub struct TranscriptionFile {
    pub path: PathBuf,
    pub filename: String,
    pub sequence_number: Option<usize>,
    pub format: FileFormat,
    pub segments: Vec<TranscriptionSegment>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FileFormat {
    Txt,
    Srt,
    Markdown,
}

#[derive(Debug, Clone)]
pub struct MergeOptions {
    pub output_format: FileFormat,
    pub time_offset_seconds: f64,
    pub remove_timestamps: bool,
    pub add_file_markers: bool,
}

impl Default for MergeOptions {
    fn default() -> Self {
        Self {
            output_format: FileFormat::Txt,
            time_offset_seconds: 0.0,
            remove_timestamps: false,
            add_file_markers: true,
        }
    }
}

pub struct TranscriptionMerger {
    files: Vec<TranscriptionFile>,
    merge_options: MergeOptions,
}

impl TranscriptionMerger {
    pub fn new(options: MergeOptions) -> Self {
        Self {
            files: Vec::new(),
            merge_options: options,
        }
    }

    pub async fn add_files(&mut self, file_paths: Vec<String>) -> Result<()> {
        for path_str in file_paths {
            let path = PathBuf::from(&path_str);
            let file = self.parse_transcription_file(&path).await?;
            self.files.push(file);
        }

        // Sort files by sequence number
        self.files
            .sort_by_key(|f| f.sequence_number.unwrap_or(999999));

        Ok(())
    }

    async fn parse_transcription_file(&self, path: &Path) -> Result<TranscriptionFile> {
        let content = fs::read_to_string(path).await?;
        let filename = path
            .file_name()
            .ok_or_else(|| anyhow!("Invalid filename"))?
            .to_string_lossy()
            .to_string();

        let format = self.detect_format(path, &content)?;
        let sequence_number = self.extract_sequence_number(&filename);

        let segments = match format {
            FileFormat::Srt => self.parse_srt(&content, &filename)?,
            FileFormat::Txt => self.parse_txt(&content, &filename)?,
            FileFormat::Markdown => self.parse_markdown(&content, &filename)?,
        };

        Ok(TranscriptionFile {
            path: path.to_path_buf(),
            filename,
            sequence_number,
            format,
            segments,
        })
    }

    fn detect_format(&self, path: &Path, content: &str) -> Result<FileFormat> {
        if let Some(ext) = path.extension() {
            match ext.to_string_lossy().to_lowercase().as_str() {
                "srt" => return Ok(FileFormat::Srt),
                "md" => return Ok(FileFormat::Markdown),
                "txt" => {
                    // Check if it's actually SRT format
                    if self.looks_like_srt(content) {
                        return Ok(FileFormat::Srt);
                    }
                    return Ok(FileFormat::Txt);
                }
                _ => {}
            }
        }

        // Fallback to content-based detection
        if self.looks_like_srt(content) {
            Ok(FileFormat::Srt)
        } else if content.contains("# ") || content.contains("## ") {
            Ok(FileFormat::Markdown)
        } else {
            Ok(FileFormat::Txt)
        }
    }

    fn looks_like_srt(&self, content: &str) -> bool {
        lazy_static::lazy_static! {
            static ref SRT_PATTERN: Regex =
                Regex::new(r"\d+\s*\n\d{2}:\d{2}:\d{2}[,\.]\d{3} --> \d{2}:\d{2}:\d{2}[,\.]\d{3}")
                    .unwrap();
        }
        SRT_PATTERN.is_match(content)
    }

    fn extract_sequence_number(&self, filename: &str) -> Option<usize> {
        lazy_static::lazy_static! {
            static ref SEQ_PATTERNS: Vec<Regex> = vec![
                Regex::new(r"chunk[_-]?(\d+)").unwrap(),
                Regex::new(r"part[_-]?(\d+)").unwrap(),
                Regex::new(r"segment[_-]?(\d+)").unwrap(),
                Regex::new(r"(\d+)").unwrap(), // fallback: any number
            ];
        }

        for regex in SEQ_PATTERNS.iter() {
            if let Some(captures) = regex.captures(filename) {
                if let Some(num_str) = captures.get(1) {
                    if let Ok(num) = num_str.as_str().parse::<usize>() {
                        return Some(num);
                    }
                }
            }
        }

        None
    }

    fn parse_srt(&self, content: &str, filename: &str) -> Result<Vec<TranscriptionSegment>> {
        let mut segments = Vec::new();
        let blocks: Vec<&str> = content.split("\n\n").collect();

        for (index, block) in blocks.iter().enumerate() {
            let lines: Vec<&str> = block.trim().lines().collect();
            if lines.len() < 3 {
                continue;
            }

            // Parse timestamp line (format: 00:00:00,000 --> 00:00:01,000)
            let timestamp_line = lines[1];
            if let Some((start_str, end_str)) = timestamp_line.split_once(" --> ") {
                let start_time = self.parse_srt_timestamp(start_str)?;
                let end_time = Some(self.parse_srt_timestamp(end_str)?);

                // Join remaining lines as text
                let text = lines[2..].join(" ").trim().to_string();

                if !text.is_empty() {
                    segments.push(TranscriptionSegment {
                        start_time,
                        end_time,
                        text,
                        file_index: index,
                        original_filename: filename.to_string(),
                    });
                }
            }
        }

        Ok(segments)
    }

    fn parse_srt_timestamp(&self, timestamp_str: &str) -> Result<f64> {
        // Parse format: 00:00:00,000 or 00:00:00.000
        let normalized = timestamp_str.replace(',', ".");
        let parts: Vec<&str> = normalized.split(':').collect();

        if parts.len() != 3 {
            return Err(anyhow!("Invalid timestamp format: {}", timestamp_str));
        }

        let hours: f64 = parts[0].parse()?;
        let minutes: f64 = parts[1].parse()?;
        let seconds: f64 = parts[2].parse()?;

        Ok(hours * 3600.0 + minutes * 60.0 + seconds)
    }

    fn parse_txt(&self, content: &str, filename: &str) -> Result<Vec<TranscriptionSegment>> {
        let mut segments = Vec::new();

        // Pattern indices (used for dispatch):
        // 0: Gemini [MM:SS:ddd] (3-digit ms suffix) — unambiguous
        // 1: Gemini [MM:SS:d] (1-digit ms suffix) — unambiguous
        // 2: Gemini [MM:SS:dd] where dd >= 60 — unambiguous
        // 3: [HH:MM:SS.mmm] or [HH:MM:SS] — legacy bracketed
        // 4: [MM:SS] — bracketed minutes:seconds
        // 5: HH:MM:SS.mmm — unbracketed
        // 6: MM:SS — unbracketed
        // 7: Whisper [HH:MM:SS.mmm --> HH:MM:SS.mmm]
        // 8: [N] — bracketed raw seconds
        let patterns = [
            // 0: Gemini colon-ms with 3-digit suffix
            r"\[(\d{1,2}):(\d{2}):(\d{3})\]",
            // 1: Gemini colon-ms with 1-digit suffix
            r"\[(\d{1,2}):(\d{2}):(\d)\]",
            // 2: Gemini colon-ms with 2-digit suffix >= 60
            r"\[(\d{1,2}):(\d{2}):(6\d|7\d|8\d|9\d)\]",
            // 3: [HH:MM:SS.mmm] or [HH:MM:SS] format — legacy bracketed
            r"\[(\d{1,2}):(\d{2}):(\d{2})(?:[\.,](\d{1,3}))?\]",
            // 4: [MM:SS] format
            r"\[(\d{1,2}):(\d{2})\]",
            // 5: HH:MM:SS.mmm — unbracketed
            r"^(\d{1,2}):(\d{2}):(\d{2})(?:[\.,](\d{1,3}))?(?:\s|$)",
            // 6: MM:SS — unbracketed
            r"^(\d{1,2}):(\d{2})(?:\s|$)",
            // 7: Whisper range
            r"\[(\d{1,2}):(\d{2}):(\d{2})(?:[\.,](\d{1,3}))?\s*-->\s*\d{1,2}:\d{2}:\d{2}(?:[\.,]\d{1,3})?\]",
            // 8: [N] — raw seconds
            r"^\[(\d+)\]",
        ];

        let regexes: Vec<Regex> = patterns
            .iter()
            .filter_map(|pattern| Regex::new(pattern).ok())
            .collect();

        let lines: Vec<&str> = content.lines().collect();
        let mut current_time = 0.0;
        let average_read_speed = 150.0; // words per minute

        for (index, line) in lines.iter().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            let mut segment_start_time = current_time;
            let mut text = line.to_string();

            let mut found_timestamp = false;

            // Try each regex pattern
            for (pattern_idx, regex) in regexes.iter().enumerate() {
                if let Some(captures) = regex.captures(line) {
                    let parsed_time = match pattern_idx {
                        0 | 1 | 2 => {
                            // Gemini colon-ms: [MM:SS:ms] — unambiguous forms only
                            let minutes: f64 =
                                captures.get(1).unwrap().as_str().parse().unwrap_or(0.0);
                            let seconds: f64 =
                                captures.get(2).unwrap().as_str().parse().unwrap_or(0.0);
                            let ms_str = captures.get(3).unwrap().as_str();
                            let ms: f64 = match ms_str.len() {
                                1 => ms_str.parse::<f64>().unwrap_or(0.0) * 100.0, // "0" -> 000
                                2 => ms_str.parse::<f64>().unwrap_or(0.0) * 10.0,  // "60" -> 600
                                3 => ms_str.parse::<f64>().unwrap_or(0.0),          // "600" -> 600
                                _ => 0.0,
                            };
                            minutes * 60.0 + seconds + ms / 1000.0
                        }
                        3 | 5 | 7 => {
                            // [HH:MM:SS.mmm] / HH:MM:SS.mmm / Whisper range
                            let hours: f64 =
                                captures.get(1).unwrap().as_str().parse().unwrap_or(0.0);
                            let minutes: f64 =
                                captures.get(2).unwrap().as_str().parse().unwrap_or(0.0);
                            let seconds: f64 =
                                captures.get(3).unwrap().as_str().parse().unwrap_or(0.0);
                            let millis: f64 = captures
                                .get(4)
                                .and_then(|m| m.as_str().parse().ok())
                                .unwrap_or(0.0)
                                / 1000.0;
                            hours * 3600.0 + minutes * 60.0 + seconds + millis
                        }
                        4 | 6 => {
                            // [MM:SS] / MM:SS
                            let minutes: f64 =
                                captures.get(1).unwrap().as_str().parse().unwrap_or(0.0);
                            let seconds: f64 =
                                captures.get(2).unwrap().as_str().parse().unwrap_or(0.0);
                            minutes * 60.0 + seconds
                        }
                        8 => {
                            // [N] — raw seconds
                            captures
                                .get(1)
                                .unwrap()
                                .as_str()
                                .parse::<f64>()
                                .unwrap_or(current_time)
                        }
                        _ => current_time,
                    };

                    // Only update if we got a valid timestamp
                    if parsed_time >= 0.0 {
                        segment_start_time = parsed_time;
                        current_time = segment_start_time;

                        // Remove the matched timestamp from text
                        text = regex.replace(&text, "").trim().to_string();
                        found_timestamp = true;
                        break; // Stop trying other patterns
                    }
                }
            }

            // Clean up text further - remove speaker names in format "Name:" at beginning
            text = text.trim_start_matches(':').trim().to_string();
            if text.ends_with(':') && text.split_whitespace().count() == 1 {
                // If text is just "Name:", skip this line
                continue;
            }

            if !text.is_empty() {
                // Estimate duration based on word count
                let word_count = text.split_whitespace().count();
                let estimated_duration = if found_timestamp {
                    // If we found a timestamp, use word-based estimation
                    (word_count as f64 / average_read_speed) * 60.0
                } else {
                    // If no timestamp, use sequential timing
                    (word_count as f64 / average_read_speed) * 60.0
                };

                if !found_timestamp {
                    current_time += estimated_duration.max(1.0);
                }

                segments.push(TranscriptionSegment {
                    start_time: segment_start_time,
                    end_time: Some(if found_timestamp {
                        segment_start_time + estimated_duration.max(1.0)
                    } else {
                        current_time
                    }),
                    text,
                    file_index: index,
                    original_filename: filename.to_string(),
                });
            }
        }

        // If no segments found, treat entire content as one segment
        if segments.is_empty() && !content.trim().is_empty() {
            segments.push(TranscriptionSegment {
                start_time: 0.0,
                end_time: None,
                text: content.trim().to_string(),
                file_index: 0,
                original_filename: filename.to_string(),
            });
        }

        Ok(segments)
    }

    fn parse_markdown(&self, content: &str, filename: &str) -> Result<Vec<TranscriptionSegment>> {
        let mut segments = Vec::new();
        let lines: Vec<&str> = content.lines().collect();
        let mut current_time = 0.0;

        for (index, line) in lines.iter().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            // Estimate timing based on content
            let word_count = line.split_whitespace().count();
            let estimated_duration = (word_count as f64 / 150.0) * 60.0; // 150 WPM

            segments.push(TranscriptionSegment {
                start_time: current_time,
                end_time: Some(current_time + estimated_duration.max(1.0)),
                text: line.to_string(),
                file_index: index,
                original_filename: filename.to_string(),
            });

            current_time += estimated_duration.max(1.0);
        }

        Ok(segments)
    }

    pub async fn merge(&self) -> Result<String> {
        let mut all_segments = Vec::new();
        let mut cumulative_offset = self.merge_options.time_offset_seconds;

        for (file_index, file) in self.files.iter().enumerate() {
            for mut segment in file.segments.clone() {
                // Apply time offset
                segment.start_time += cumulative_offset;
                if let Some(end_time) = segment.end_time {
                    segment.end_time = Some(end_time + cumulative_offset);
                }

                all_segments.push(segment);
            }

            // Add gap between files (estimated based on last segment)
            if file_index < self.files.len() - 1 {
                if let Some(last_segment) = file.segments.last() {
                    let file_duration = last_segment
                        .end_time
                        .unwrap_or(last_segment.start_time + 30.0);
                    cumulative_offset += file_duration;
                }
            }
        }

        // Sort by start time
        all_segments.sort_by(|a, b| {
            a.start_time
                .partial_cmp(&b.start_time)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        match self.merge_options.output_format {
            FileFormat::Srt => self.format_as_srt(&all_segments),
            FileFormat::Txt => self.format_as_txt(&all_segments),
            FileFormat::Markdown => self.format_as_markdown(&all_segments),
        }
    }

    fn format_as_srt(&self, segments: &[TranscriptionSegment]) -> Result<String> {
        let mut output = String::new();

        for (index, segment) in segments.iter().enumerate() {
            output.push_str(&format!("{}\n", index + 1));

            let start = self.format_srt_timestamp(segment.start_time);
            let end = if let Some(end_time) = segment.end_time {
                self.format_srt_timestamp(end_time)
            } else {
                self.format_srt_timestamp(segment.start_time + 5.0) // Default 5 second duration
            };

            output.push_str(&format!("{} --> {}\n", start, end));

            if self.merge_options.add_file_markers {
                output.push_str(&format!(
                    "[{}] {}\n\n",
                    segment.original_filename, segment.text
                ));
            } else {
                output.push_str(&format!("{}\n\n", segment.text));
            }
        }

        Ok(output)
    }

    fn format_as_txt(&self, segments: &[TranscriptionSegment]) -> Result<String> {
        let mut output = String::new();

        for segment in segments {
            if !self.merge_options.remove_timestamps {
                let timestamp = self.format_txt_timestamp(segment.start_time);
                output.push_str(&format!("[{}] ", timestamp));
            }

            if self.merge_options.add_file_markers {
                output.push_str(&format!("[{}] ", segment.original_filename));
            }

            output.push_str(&format!("{}\n", segment.text));
        }

        Ok(output)
    }

    fn format_as_markdown(&self, segments: &[TranscriptionSegment]) -> Result<String> {
        let mut output = String::new();
        output.push_str("# Merged Transcription\n\n");

        let now: DateTime<Utc> = Utc::now();
        output.push_str(&format!(
            "*Generated on: {}*\n\n",
            now.format("%Y-%m-%d %H:%M:%S UTC")
        ));

        let mut current_file = String::new();

        for segment in segments {
            if self.merge_options.add_file_markers && segment.original_filename != current_file {
                current_file = segment.original_filename.clone();
                output.push_str(&format!("## {}\n\n", current_file));
            }

            if !self.merge_options.remove_timestamps {
                let timestamp = self.format_txt_timestamp(segment.start_time);
                output.push_str(&format!("**[{}]** ", timestamp));
            }

            output.push_str(&format!("{}\n\n", segment.text));
        }

        Ok(output)
    }

    fn format_srt_timestamp(&self, seconds: f64) -> String {
        let seconds = seconds.max(0.0);
        let total_seconds = seconds as u64;
        let hours = total_seconds / 3600;
        let minutes = (total_seconds % 3600) / 60;
        let secs = total_seconds % 60;
        let millis = ((seconds - total_seconds as f64) * 1000.0) as u32;

        format!("{:02}:{:02}:{:02},{:03}", hours, minutes, secs, millis)
    }

    fn format_txt_timestamp(&self, seconds: f64) -> String {
        let seconds = seconds.max(0.0);
        let total_seconds = seconds as u64;
        let hours = total_seconds / 3600;
        let minutes = (total_seconds % 3600) / 60;
        let secs = total_seconds % 60;

        if hours > 0 {
            format!("{:02}:{:02}:{:02}", hours, minutes, secs)
        } else {
            format!("{:02}:{:02}", minutes, secs)
        }
    }

    pub fn get_file_count(&self) -> usize {
        self.files.len()
    }

    pub fn get_total_segments(&self) -> usize {
        self.files.iter().map(|f| f.segments.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_merger() -> TranscriptionMerger {
        TranscriptionMerger::new(MergeOptions::default())
    }

    fn merger_with_options(opts: MergeOptions) -> TranscriptionMerger {
        TranscriptionMerger::new(opts)
    }

    // --- MergeOptions default ---
    #[test]
    fn test_merge_options_default() {
        let opts = MergeOptions::default();
        assert_eq!(opts.output_format, FileFormat::Txt);
        assert_eq!(opts.time_offset_seconds, 0.0);
        assert!(!opts.remove_timestamps);
        assert!(opts.add_file_markers);
    }

    // --- looks_like_srt ---
    #[test]
    fn test_looks_like_srt_valid() {
        let m = default_merger();
        let content = "1\n00:00:00,000 --> 00:00:05,000\nHello world\n";
        assert!(m.looks_like_srt(content));
    }

    #[test]
    fn test_looks_like_srt_dot_separator() {
        let m = default_merger();
        let content = "1\n00:00:00.000 --> 00:00:05.000\nHello\n";
        assert!(m.looks_like_srt(content));
    }

    #[test]
    fn test_looks_like_srt_plain_text() {
        let m = default_merger();
        assert!(!m.looks_like_srt("Just some plain text."));
    }

    // --- extract_sequence_number ---
    #[test]
    fn test_extract_sequence_number_simple() {
        let m = default_merger();
        assert_eq!(m.extract_sequence_number("chunk_01.txt"), Some(1));
        assert_eq!(m.extract_sequence_number("part_5.srt"), Some(5));
        assert_eq!(m.extract_sequence_number("file42.txt"), Some(42));
    }

    #[test]
    fn test_extract_sequence_number_no_number() {
        let m = default_merger();
        assert_eq!(m.extract_sequence_number("notes.txt"), None);
    }

    #[test]
    fn test_extract_sequence_number_specific_patterns_first() {
        let m = default_merger();
        // Specific patterns should match before the generic digit pattern
        assert_eq!(m.extract_sequence_number("session2_chunk_07.txt"), Some(7));
        assert_eq!(m.extract_sequence_number("2024_part_03.srt"), Some(3));
        assert_eq!(m.extract_sequence_number("v2_segment_11.txt"), Some(11));
    }

    // --- parse_srt_timestamp ---
    #[test]
    fn test_parse_srt_timestamp_comma() {
        let m = default_merger();
        let result = m.parse_srt_timestamp("01:02:03,456").unwrap();
        let expected = 1.0 * 3600.0 + 2.0 * 60.0 + 3.456;
        assert!((result - expected).abs() < 0.001);
    }

    #[test]
    fn test_parse_srt_timestamp_dot() {
        let m = default_merger();
        let result = m.parse_srt_timestamp("00:00:10.500").unwrap();
        assert!((result - 10.5).abs() < 0.001);
    }

    #[test]
    fn test_parse_srt_timestamp_zero() {
        let m = default_merger();
        let result = m.parse_srt_timestamp("00:00:00,000").unwrap();
        assert!((result - 0.0).abs() < 0.001);
    }

    #[test]
    fn test_parse_srt_timestamp_invalid() {
        let m = default_merger();
        assert!(m.parse_srt_timestamp("invalid").is_err());
        assert!(m.parse_srt_timestamp("00:00").is_err());
    }

    // --- format_srt_timestamp ---
    #[test]
    fn test_format_srt_timestamp() {
        let m = default_merger();
        assert_eq!(m.format_srt_timestamp(0.0), "00:00:00,000");
        assert_eq!(m.format_srt_timestamp(61.5), "00:01:01,500");
        assert_eq!(m.format_srt_timestamp(3661.123), "01:01:01,123");
    }

    // --- format_txt_timestamp ---
    #[test]
    fn test_format_txt_timestamp_no_hours() {
        let m = default_merger();
        assert_eq!(m.format_txt_timestamp(0.0), "00:00");
        assert_eq!(m.format_txt_timestamp(65.0), "01:05");
        assert_eq!(m.format_txt_timestamp(599.0), "09:59");
    }

    #[test]
    fn test_format_txt_timestamp_with_hours() {
        let m = default_merger();
        assert_eq!(m.format_txt_timestamp(3600.0), "01:00:00");
        assert_eq!(m.format_txt_timestamp(3661.0), "01:01:01");
    }

    // --- detect_format ---
    #[test]
    fn test_detect_format_by_extension() {
        let m = default_merger();
        assert_eq!(
            m.detect_format(Path::new("file.srt"), "").unwrap(),
            FileFormat::Srt
        );
        assert_eq!(
            m.detect_format(Path::new("file.md"), "").unwrap(),
            FileFormat::Markdown
        );
        assert_eq!(
            m.detect_format(Path::new("file.txt"), "plain text")
                .unwrap(),
            FileFormat::Txt
        );
    }

    #[test]
    fn test_detect_format_txt_with_srt_content() {
        let m = default_merger();
        let srt_content = "1\n00:00:00,000 --> 00:00:05,000\nText\n";
        assert_eq!(
            m.detect_format(Path::new("file.txt"), srt_content).unwrap(),
            FileFormat::Srt
        );
    }

    #[test]
    fn test_detect_format_fallback_markdown() {
        let m = default_merger();
        assert_eq!(
            m.detect_format(Path::new("file"), "# Heading\nContent")
                .unwrap(),
            FileFormat::Markdown
        );
    }

    #[test]
    fn test_detect_format_fallback_txt() {
        let m = default_merger();
        assert_eq!(
            m.detect_format(Path::new("file"), "Just some text")
                .unwrap(),
            FileFormat::Txt
        );
    }

    // --- parse_srt ---
    #[test]
    fn test_parse_srt_basic() {
        let m = default_merger();
        let content = "1\n00:00:00,000 --> 00:00:05,000\nHello world\n\n2\n00:00:05,000 --> 00:00:10,000\nSecond line\n";
        let segments = m.parse_srt(content, "test.srt").unwrap();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].text, "Hello world");
        assert!((segments[0].start_time - 0.0).abs() < 0.001);
        assert!((segments[0].end_time.unwrap() - 5.0).abs() < 0.001);
        assert_eq!(segments[1].text, "Second line");
    }

    #[test]
    fn test_parse_srt_empty() {
        let m = default_merger();
        let segments = m.parse_srt("", "test.srt").unwrap();
        assert!(segments.is_empty());
    }

    // --- parse_txt ---
    #[test]
    fn test_parse_txt_with_timestamps() {
        let m = default_merger();
        let content = "[00:00:05] Hello\n[00:00:10] World\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].text, "Hello");
        assert_eq!(segments[1].text, "World");
    }

    #[test]
    fn test_parse_txt_plain() {
        let m = default_merger();
        let content = "Just a plain sentence.";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert!(!segments.is_empty());
        assert!(segments[0].text.contains("Just a plain sentence"));
    }

    #[test]
    fn test_parse_txt_plain_with_numbers_not_stripped() {
        let m = default_merger();
        let content = "He bought 5 apples and 10 oranges.";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 1);
        // Numbers in plain text must NOT be stripped or treated as timestamps
        assert!(segments[0].text.contains("5 apples"));
        assert!(segments[0].text.contains("10 oranges"));
    }

    #[test]
    fn test_parse_txt_bracketed_seconds_format() {
        let m = default_merger();
        let content = "[0] Introduction\n[30] Main topic\n[60] Conclusion\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].text, "Introduction");
        assert!((segments[0].start_time - 0.0).abs() < 0.001);
        assert_eq!(segments[1].text, "Main topic");
        assert!((segments[1].start_time - 30.0).abs() < 0.001);
        assert_eq!(segments[2].text, "Conclusion");
        assert!((segments[2].start_time - 60.0).abs() < 0.001);
    }

    #[test]
    fn test_parse_txt_bracketed_seconds_at_or_above_one_hour() {
        let m = default_merger();
        let content = "[0] Intro\n[3600] Chapter 2\n[7200] Outro\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].text, "Intro");
        assert!((segments[0].start_time - 0.0).abs() < 0.001);
        assert_eq!(segments[1].text, "Chapter 2");
        assert!((segments[1].start_time - 3600.0).abs() < 0.001);
        assert_eq!(segments[2].text, "Outro");
        assert!((segments[2].start_time - 7200.0).abs() < 0.001);
    }

    #[test]
    fn test_parse_txt_empty_lines_skipped() {
        let m = default_merger();
        let content = "Line one\n\n\nLine two\n";
        let segments = m.parse_txt(content, "test.txt").unwrap();
        assert_eq!(segments.len(), 2);
    }

    // --- parse_markdown ---
    #[test]
    fn test_parse_markdown_skips_headers() {
        let m = default_merger();
        let content = "# Title\n\nSome content\n\n## Section\n\nMore content\n";
        let segments = m.parse_markdown(content, "test.md").unwrap();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].text, "Some content");
        assert_eq!(segments[1].text, "More content");
    }

    // --- format_as_srt ---
    #[test]
    fn test_format_as_srt() {
        let m = merger_with_options(MergeOptions {
            add_file_markers: false,
            ..MergeOptions::default()
        });
        let segments = vec![TranscriptionSegment {
            start_time: 0.0,
            end_time: Some(5.0),
            text: "Hello".to_string(),
            file_index: 0,
            original_filename: "test.srt".to_string(),
        }];
        let result = m.format_as_srt(&segments).unwrap();
        assert!(result.contains("00:00:00,000 --> 00:00:05,000"));
        assert!(result.contains("Hello"));
    }

    // --- format_as_txt ---
    #[test]
    fn test_format_as_txt_with_timestamps_and_markers() {
        let m = default_merger();
        let segments = vec![TranscriptionSegment {
            start_time: 65.0,
            end_time: Some(70.0),
            text: "Content".to_string(),
            file_index: 0,
            original_filename: "audio.txt".to_string(),
        }];
        let result = m.format_as_txt(&segments).unwrap();
        assert!(result.contains("[01:05]"));
        assert!(result.contains("[audio.txt]"));
        assert!(result.contains("Content"));
    }

    #[test]
    fn test_format_as_txt_no_timestamps() {
        let m = merger_with_options(MergeOptions {
            remove_timestamps: true,
            add_file_markers: false,
            ..MergeOptions::default()
        });
        let segments = vec![TranscriptionSegment {
            start_time: 65.0,
            end_time: Some(70.0),
            text: "Content".to_string(),
            file_index: 0,
            original_filename: "audio.txt".to_string(),
        }];
        let result = m.format_as_txt(&segments).unwrap();
        assert!(!result.contains("[01:05]"));
        assert!(!result.contains("[audio.txt]"));
        assert_eq!(result.trim(), "Content");
    }

    // --- get_file_count / get_total_segments ---
    #[test]
    fn test_empty_merger_counts() {
        let m = default_merger();
        assert_eq!(m.get_file_count(), 0);
        assert_eq!(m.get_total_segments(), 0);
    }

    // --- Gemini colon-ms timestamp formats ---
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
}
