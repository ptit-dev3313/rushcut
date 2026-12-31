use anyhow::{anyhow, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use url::Url;

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const YOUTUBE_UPLOAD_SCOPE: &str = "https://www.googleapis.com/auth/youtube.upload";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OAuthCredentials {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: DateTime<Utc>,
}

impl OAuthTokens {
    pub fn is_expired(&self) -> bool {
        Utc::now() + Duration::seconds(60) >= self.expires_at
    }
}

pub struct YouTubeAuth {
    config_dir: PathBuf,
}

impl YouTubeAuth {
    pub fn new() -> Result<Self> {
        let dir = directories::ProjectDirs::from("com", "RushCut", "RushCut")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".rushcut"));
        std::fs::create_dir_all(&dir)?;
        Ok(Self { config_dir: dir })
    }

    fn creds_path(&self) -> PathBuf {
        self.config_dir.join("youtube_oauth_creds.json")
    }

    fn tokens_path(&self) -> PathBuf {
        self.config_dir.join("youtube_oauth_tokens.json")
    }

    pub fn load_credentials(&self) -> Option<OAuthCredentials> {
        let s = std::fs::read_to_string(self.creds_path()).ok()?;
        serde_json::from_str(&s).ok()
    }

    pub fn save_credentials(&self, creds: &OAuthCredentials) -> Result<()> {
        std::fs::write(self.creds_path(), serde_json::to_string_pretty(creds)?)?;
        Ok(())
    }

    pub fn load_tokens(&self) -> Option<OAuthTokens> {
        let s = std::fs::read_to_string(self.tokens_path()).ok()?;
        serde_json::from_str(&s).ok()
    }

    pub fn save_tokens(&self, tokens: &OAuthTokens) -> Result<()> {
        std::fs::write(self.tokens_path(), serde_json::to_string_pretty(tokens)?)?;
        Ok(())
    }

    pub fn sign_out(&self) {
        let _ = std::fs::remove_file(self.tokens_path());
    }

    /// Runs the interactive Google OAuth 2.0 Desktop PKCE loopback flow in the user's browser.
    pub fn authorize_interactive(&self, creds: &OAuthCredentials) -> Result<OAuthTokens> {
        if creds.client_id.trim().is_empty() || creds.client_secret.trim().is_empty() {
            return Err(anyhow!(
                "Enter your Google OAuth Client ID and Client Secret first."
            ));
        }

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{}/callback", port);

        // Generate PKCE verifier & S256 challenge
        let mut verifier_bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut verifier_bytes);
        let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
        let challenge_hash = Sha256::digest(code_verifier.as_bytes());
        let code_challenge = URL_SAFE_NO_PAD.encode(challenge_hash);

        let mut auth_url = Url::parse(GOOGLE_AUTH_URL)?;
        auth_url
            .query_pairs_mut()
            .append_pair("client_id", creds.client_id.trim())
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", YOUTUBE_UPLOAD_SCOPE)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("code_challenge", &code_challenge)
            .append_pair("code_challenge_method", "S256");

        open::that(auth_url.as_str())?;

        // Wait for loopback callback
        let (mut stream, _) = listener.accept()?;
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf)?;
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or("");
        let path_part = first_line.split_whitespace().nth(1).unwrap_or("/");
        let full_cb = Url::parse(&format!("http://127.0.0.1:{}{}", port, path_part))?;

        let code = full_cb
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.to_string())
            .ok_or_else(|| anyhow!("OAuth callback did not contain an authorization code"))?;

        let html = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body style='font-family:sans-serif;background:#111;color:#eee;text-align:center;padding:60px'><h1>RushCut Connected to YouTube!</h1><p>You can close this tab and return to RushCut.</p></body></html>";
        let _ = stream.write_all(html.as_bytes());

        // Exchange code for tokens
        let client = Client::new();
        let resp = client
            .post(GOOGLE_TOKEN_URL)
            .form(&[
                ("code", code.as_str()),
                ("client_id", creds.client_id.trim()),
                ("client_secret", creds.client_secret.trim()),
                ("redirect_uri", redirect_uri.as_str()),
                ("grant_type", "authorization_code"),
                ("code_verifier", code_verifier.as_str()),
            ])
            .send()?
            .error_for_status()?;

        #[derive(Deserialize)]
        struct TokenResponse {
            access_token: String,
            refresh_token: Option<String>,
            expires_in: i64,
        }

        let tr: TokenResponse = resp.json()?;
        let tokens = OAuthTokens {
            access_token: tr.access_token,
            refresh_token: tr.refresh_token,
            expires_at: Utc::now() + Duration::seconds(tr.expires_in),
        };

        self.save_credentials(creds)?;
        self.save_tokens(&tokens)?;
        Ok(tokens)
    }

    pub fn ensure_valid_access_token(&self) -> Result<String> {
        let creds = self
            .load_credentials()
            .ok_or_else(|| anyhow!("YouTube OAuth credentials not configured"))?;
        let mut tokens = self
            .load_tokens()
            .ok_or_else(|| anyhow!("Not signed in to YouTube yet"))?;

        if !tokens.is_expired() {
            return Ok(tokens.access_token);
        }

        let refresh = tokens
            .refresh_token
            .clone()
            .ok_or_else(|| anyhow!("Refresh token missing — please reconnect YouTube"))?;

        let client = Client::new();
        let resp = client
            .post(GOOGLE_TOKEN_URL)
            .form(&[
                ("client_id", creds.client_id.trim()),
                ("client_secret", creds.client_secret.trim()),
                ("refresh_token", refresh.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()?
            .error_for_status()?;

        #[derive(Deserialize)]
        struct RefreshResponse {
            access_token: String,
            expires_in: i64,
        }

        let rr: RefreshResponse = resp.json()?;
        tokens.access_token = rr.access_token;
        tokens.expires_at = Utc::now() + Duration::seconds(rr.expires_in);
        self.save_tokens(&tokens)?;
        Ok(tokens.access_token)
    }
}
