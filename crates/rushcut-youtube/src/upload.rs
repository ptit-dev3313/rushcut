use anyhow::{anyhow, Result};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const YOUTUBE_RESUMABLE_UPLOAD_URL: &str =
    "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PrivacyStatus {
    Private,
    Unlisted,
    Public,
}

impl PrivacyStatus {
    pub fn as_api_str(self) -> &'static str {
        match self {
            PrivacyStatus::Private => "private",
            PrivacyStatus::Unlisted => "unlisted",
            PrivacyStatus::Public => "public",
        }
    }
}

#[derive(Debug, Clone)]
pub struct UploadMetadata {
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub privacy: PrivacyStatus,
    pub made_for_kids: bool,
    /// YouTube category ID ("27" = Education, "28" = Science & Technology, "22" = People & Blogs).
    pub category_id: String,
}

impl Default for UploadMetadata {
    fn default() -> Self {
        Self {
            title: "My RushCut Tutorial".into(),
            description: "Recorded and edited with RushCut.".into(),
            tags: vec!["tutorial".into(), "explainer".into()],
            privacy: PrivacyStatus::Unlisted,
            made_for_kids: false,
            category_id: "27".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct UploadProgress {
    pub bytes_sent: u64,
    pub total_bytes: u64,
    pub fraction: f32,
}

#[derive(Debug, Clone)]
pub struct UploadedVideo {
    pub video_id: String,
    pub url: String,
}

/// Uploads an MP4 video to YouTube using the Data API v3 chunked resumable upload protocol.
pub fn upload_video_resumable<F>(
    access_token: &str,
    video_path: &Path,
    metadata: &UploadMetadata,
    mut on_progress: F,
) -> Result<UploadedVideo>
where
    F: FnMut(UploadProgress),
{
    let file_meta = std::fs::metadata(video_path)?;
    let total_bytes = file_meta.len();
    if total_bytes == 0 {
        return Err(anyhow!("Video file is empty"));
    }

    let client = Client::builder().build()?;

    let body = serde_json::json!({
        "snippet": {
            "title": metadata.title,
            "description": metadata.description,
            "tags": metadata.tags,
            "categoryId": metadata.category_id,
        },
        "status": {
            "privacyStatus": metadata.privacy.as_api_str(),
            "selfDeclaredMadeForKids": metadata.made_for_kids,
        }
    });

    // Step 1: Initiate resumable upload session
    let init_resp = client
        .post(YOUTUBE_RESUMABLE_UPLOAD_URL)
        .bearer_auth(access_token)
        .header("X-Upload-Content-Length", total_bytes.to_string())
        .header("X-Upload-Content-Type", "video/mp4")
        .json(&body)
        .send()?
        .error_for_status()?;

    let upload_uri = init_resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| anyhow!("YouTube did not return a resumable upload Location header"))?
        .to_string();

    // Step 2: Stream file in 4 MiB chunks (multiple of 256 KiB as required by Google API)
    const CHUNK_SIZE: usize = 4 * 1024 * 1024;
    let mut file = File::open(video_path)?;
    let mut offset: u64 = 0;
    let mut buf = vec![0u8; CHUNK_SIZE];

    while offset < total_bytes {
        let to_read = ((total_bytes - offset) as usize).min(CHUNK_SIZE);
        file.read_exact(&mut buf[..to_read])?;
        let end_byte = offset + to_read as u64 - 1;
        let content_range = format!("bytes {}-{}/{}", offset, end_byte, total_bytes);

        let resp = client
            .put(&upload_uri)
            .bearer_auth(access_token)
            .header("Content-Type", "video/mp4")
            .header("Content-Range", content_range)
            .body(buf[..to_read].to_vec())
            .send()?;

        offset += to_read as u64;
        on_progress(UploadProgress {
            bytes_sent: offset,
            total_bytes,
            fraction: (offset as f32 / total_bytes as f32).clamp(0.0, 1.0),
        });

        let status = resp.status().as_u16();
        if status == 200 || status == 201 {
            #[derive(Deserialize)]
            struct VideoResp {
                id: String,
            }
            let parsed: VideoResp = resp.json()?;
            return Ok(UploadedVideo {
                url: format!("https://youtu.be/{}", parsed.id),
                video_id: parsed.id,
            });
        } else if status != 308 {
            let err_txt = resp.text().unwrap_or_default();
            return Err(anyhow!(
                "YouTube chunk upload failed (HTTP {}): {}",
                status,
                err_txt
            ));
        }
    }

    Err(anyhow!("Upload finished without receiving YouTube video ID"))
}
