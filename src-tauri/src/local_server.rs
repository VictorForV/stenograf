use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;
use tokio_util::io::ReaderStream;

/// Short timeout for lightweight requests (health, auth, polling).
const SHORT_TIMEOUT: Duration = Duration::from_secs(15);
/// Timeout for downloading the result text.
const RESULT_TIMEOUT: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------
// Response types
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct HealthResponse {
    pub service: String,
    pub version: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct AuthMeResponse {
    pub role: String,
    pub key_name: String,
    pub key_prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResponse {
    pub id: String,
    pub status: String,
    pub file_name: Option<String>,
    pub asr_model: Option<String>,
    pub diarization: Option<bool>,
    pub progress: Option<f64>,
    pub result_text: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct JobResultResponse {
    pub job_id: String,
    pub text: String,
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

pub struct LocalServerClient {
    client: Client,
    base_url: String,
    api_key: String,
}

impl LocalServerClient {
    pub fn new(base_url: &str, api_key: &str) -> Self {
        let base_url = base_url.trim_end_matches('/').to_string();
        // No client-level timeout — each method sets its own.
        let client = Client::builder()
            .build()
            .expect("Failed to create HTTP client");
        Self {
            client,
            base_url,
            api_key: api_key.to_string(),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    // -----------------------------------------------------------------------
    // GET /healthz  (no auth)
    // -----------------------------------------------------------------------
    pub async fn health_check(&self) -> Result<HealthResponse> {
        let url = format!("{}/healthz", self.base_url);

        let resp = self
            .client
            .get(&url)
            .timeout(SHORT_TIMEOUT)
            .send()
            .await
            .map_err(|e| anyhow!("Health check request failed: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Health check failed with status {}: {}",
                status.as_u16(),
                body
            ));
        }

        let health: HealthResponse = resp
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse health response: {}", e))?;

        if health.service != "stenograf-locald" {
            return Err(anyhow!(
                "Unexpected service name: expected \"stenograf-locald\", got \"{}\"",
                health.service
            ));
        }

        if health.status != "ok" {
            return Err(anyhow!(
                "Server reports unhealthy status: \"{}\"",
                health.status
            ));
        }

        Ok(health)
    }

    // -----------------------------------------------------------------------
    // GET /v1/auth/me  (Bearer auth)
    // -----------------------------------------------------------------------
    pub async fn auth_check(&self) -> Result<AuthMeResponse> {
        let url = format!("{}/v1/auth/me", self.base_url);

        let resp = self
            .client
            .get(&url)
            .timeout(SHORT_TIMEOUT)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| anyhow!("Auth check request failed: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return match status.as_u16() {
                401 => Err(anyhow!(
                    "Authentication failed (401): invalid or missing API key. {}",
                    body
                )),
                403 => Err(anyhow!(
                    "Authorization failed (403): insufficient permissions. {}",
                    body
                )),
                _ => Err(anyhow!(
                    "Auth check failed with status {}: {}",
                    status.as_u16(),
                    body
                )),
            };
        }

        resp.json()
            .await
            .map_err(|e| anyhow!("Failed to parse auth response: {}", e))
    }

    // -----------------------------------------------------------------------
    // POST /v1/jobs  (multipart: file + diarization)
    // Streams the file from disk — no full materialisation in RAM.
    // No per-request timeout: upload of large media files can take a while.
    // -----------------------------------------------------------------------
    pub async fn create_job(&self, file_path: &Path, diarization: bool) -> Result<JobResponse> {
        let url = format!("{}/v1/jobs", self.base_url);

        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("upload")
            .to_string();

        let file = tokio::fs::File::open(file_path)
            .await
            .map_err(|e| anyhow!("Failed to open file {}: {}", file_path.display(), e))?;

        let metadata = file
            .metadata()
            .await
            .map_err(|e| anyhow!("Failed to read file metadata: {}", e))?;
        let file_len = metadata.len();

        let stream = ReaderStream::new(file);
        let body = reqwest::Body::wrap_stream(stream);

        let file_part = reqwest::multipart::Part::stream_with_length(body, file_len)
            .file_name(file_name)
            .mime_str("application/octet-stream")
            .map_err(|e| anyhow!("Failed to set MIME type: {}", e))?;

        let form = reqwest::multipart::Form::new()
            .part("file", file_part)
            .text("diarization", diarization.to_string());

        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .multipart(form)
            .send()
            .await
            .map_err(|e| anyhow!("Create job request failed: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Create job failed with status {}: {}",
                status.as_u16(),
                body
            ));
        }

        resp.json()
            .await
            .map_err(|e| anyhow!("Failed to parse create job response: {}", e))
    }

    // -----------------------------------------------------------------------
    // GET /v1/jobs/{id}  (Bearer auth)
    // -----------------------------------------------------------------------
    pub async fn get_job_status(&self, job_id: &str) -> Result<JobResponse> {
        let url = format!("{}/v1/jobs/{}", self.base_url, job_id);

        let resp = self
            .client
            .get(&url)
            .timeout(SHORT_TIMEOUT)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| anyhow!("Get job status request failed: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Get job status failed with status {}: {}",
                status.as_u16(),
                body
            ));
        }

        resp.json()
            .await
            .map_err(|e| anyhow!("Failed to parse job status response: {}", e))
    }

    // -----------------------------------------------------------------------
    // GET /v1/jobs/{id}/result  (Bearer auth)
    // -----------------------------------------------------------------------
    pub async fn get_job_result(&self, job_id: &str) -> Result<JobResultResponse> {
        let url = format!("{}/v1/jobs/{}/result", self.base_url, job_id);

        let resp = self
            .client
            .get(&url)
            .timeout(RESULT_TIMEOUT)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|e| anyhow!("Get job result request failed: {}", e))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Get job result failed with status {}: {}",
                status.as_u16(),
                body
            ));
        }

        resp.json()
            .await
            .map_err(|e| anyhow!("Failed to parse job result response: {}", e))
    }
}
