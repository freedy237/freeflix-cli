//! HTTP client for the FreeFlix core.
//!
//! Uses `wreq` with browser emulation (TLS/JA3/JA4, HTTP/2 fingerprints,
//! header order) and a shared cookie store. A real browser-like fingerprint is
//! required by the sources (Cloudflare, signed player APIs, custom challenge
//! cookies). `wreq` does not follow redirects by default — we enable them.

use async_trait::async_trait;
use std::time::Duration;
use thiserror::Error;
use wreq::Client;
use wreq_util::Emulation;

#[derive(Debug, Error, Clone)]
pub enum HttpError {
    #[error("request failed: {0}")]
    Request(String),
    #[error("response read failed: {0}")]
    Body(String),
    #[error("client init failed: {0}")]
    Init(String),
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    /// Final URL after redirects.
    pub final_url: String,
    pub body: String,
}

#[async_trait]
pub trait HttpClient: Send + Sync {
    async fn get(&self, url: &str) -> Result<HttpResponse, HttpError>;

    async fn get_with_headers(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, HttpError>;

    /// POST a JSON body. The caller normally supplies `Content-Type` and the
    /// CSRF/referer headers required by the site.
    async fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Result<HttpResponse, HttpError>;
}

/// Real client backed by wreq.
pub struct WreqHttpClient {
    client: Client,
}

impl WreqHttpClient {
    pub fn new() -> Result<Self, HttpError> {
        let client = Client::builder()
            .emulation(Emulation::Chrome149)
            .cookie_store(true)
            // wreq defaults to Policy::none() (reqwest follows by default).
            .redirect(wreq::redirect::Policy::default())
            // No call in the clients may hang a screen forever. Downloads run
            // through yt-dlp and have their own retry policy.
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| HttpError::Init(e.to_string()))?;
        Ok(Self { client })
    }

    async fn collect(resp: wreq::Response) -> Result<HttpResponse, HttpError> {
        let status = resp.status().as_u16();
        let final_url = resp.uri().to_string();
        let body = resp
            .text()
            .await
            .map_err(|e| HttpError::Body(e.to_string()))?;
        Ok(HttpResponse {
            status,
            final_url,
            body,
        })
    }
}

#[async_trait]
impl HttpClient for WreqHttpClient {
    async fn get(&self, url: &str) -> Result<HttpResponse, HttpError> {
        self.get_with_headers(url, &[]).await
    }

    async fn get_with_headers(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, HttpError> {
        let mut req = self.client.get(url);
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| HttpError::Request(e.to_string()))?;
        Self::collect(resp).await
    }

    async fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Result<HttpResponse, HttpError> {
        let mut req = self.client.post(url);
        let has_content_type = headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        if !has_content_type {
            req = req.header("Content-Type", "application/json");
        }
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let resp = req
            .body(body.to_owned())
            .send()
            .await
            .map_err(|e| HttpError::Request(e.to_string()))?;
        Self::collect(resp).await
    }
}
