use super::models::{GeminiRequest, GeminiResponse, Part};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Create debug directory at the given path.
pub fn create_debug_dir(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    log::info!("Debug dump directory: {}", dir.display());
    Ok(dir.to_path_buf())
}

/// Dump request JSON with audio base64 replaced by a size placeholder.
pub fn dump_request(
    dir: &Path,
    chunk_index: usize,
    request: &GeminiRequest,
    url: &str,
) -> Result<()> {
    let mut sanitized = request.clone();
    for content in &mut sanitized.contents {
        for part in &mut content.parts {
            if let Part::InlineData { inline_data } = part {
                let byte_count = inline_data.data.len();
                inline_data.data = format!("<base64 audio, {} bytes>", byte_count);
            }
        }
    }

    let dump = serde_json::json!({
        "url": url,
        "request": sanitized,
    });

    let path = dir.join(format!("chunk_{:03}_request.json", chunk_index + 1));
    std::fs::write(&path, serde_json::to_string_pretty(&dump)?)?;
    log::info!("Dumped request: {}", path.display());
    Ok(())
}

/// Dump full response JSON.
pub fn dump_response(dir: &Path, chunk_index: usize, response: &GeminiResponse) -> Result<()> {
    let path = dir.join(format!("chunk_{:03}_response.json", chunk_index + 1));
    std::fs::write(&path, serde_json::to_string_pretty(response)?)?;
    log::info!("Dumped response: {}", path.display());
    Ok(())
}
