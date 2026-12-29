//! HTTP client for the FreeFlix core.
//!
//! Uses `wreq` with browser emulation (TLS/JA3/JA4, HTTP/2 fingerprints,
//! header order) and a shared cookie store. A real browser-like fingerprint is
//! required by the sources (Cloudflare, signed player APIs, custom challenge
//! cookies). `wreq` does not follow redirects by default — we enable them.

use async_trait::async_trait;
use futures_util::{Stream, StreamExt};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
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

/// Runtime driving every connection. Callers run on short-lived runtimes; a
/// pooled connection must outlive them to be reused by the next call.
fn io_runtime() -> Result<&'static tokio::runtime::Runtime, HttpError> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("freeflix-http")
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| HttpError::Init(error.clone()))
}

/// Run a future on the runtime that owns the connections, for transfers that
/// read a response piece by piece.
pub fn block_on_io<F: std::future::Future>(future: F) -> Result<F::Output, HttpError> {
    Ok(io_runtime()?.block_on(future))
}

/// Response read piece by piece, never held in memory as a whole.
pub struct StreamResponse {
    pub status: u16,
    pub content_type: String,
    headers: Vec<(String, String)>,
    /// Announced size of this body.
    pub length: Option<u64>,
    body: Pin<Box<dyn Stream<Item = wreq::Result<bytes::Bytes>> + Send>>,
}

impl StreamResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The whole body, for a small text.
    pub async fn text(self) -> Result<String, HttpError> {
        Ok(String::from_utf8_lossy(&self.bytes().await?).into_owned())
    }

    /// The whole body as it is, for a file of a few kilobytes.
    pub async fn bytes(mut self) -> Result<Vec<u8>, HttpError> {
        let mut body = Vec::new();
        while let Some(piece) = self.chunk().await? {
            body.extend(piece);
        }
        Ok(body)
    }

    /// Next piece, `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        match self.body.next().await {
            Some(Ok(chunk)) => Ok(Some(chunk.to_vec())),
            Some(Err(error)) => Err(HttpError::Body(error.to_string())),
            None => Ok(None),
        }
    }
}

/// Cancels the request when the caller gives up (timeout, closed page).
struct RequestTask(tokio::task::JoinHandle<Result<HttpResponse, HttpError>>);

impl Drop for RequestTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}


/// Apply headers as raw bytes. `RequestBuilder::header` takes `&str` through
/// `HeaderValue::from_str`, which rejects obs-text (bytes >= 0x80). Some CDNs
/// sign a UTF-8 Referer containing zero-width characters; those bytes must be
/// sent unchanged, so build the `HeaderValue` from bytes.
fn with_headers(
    mut request: wreq::RequestBuilder,
    headers: &[(&str, &str)],
) -> Result<wreq::RequestBuilder, HttpError> {
    for (name, value) in headers {
        let name = wreq::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|error| HttpError::Request(format!("invalid header name: {error}")))?;
        let value = wreq::header::HeaderValue::from_bytes(value.as_bytes())
            .map_err(|error| HttpError::Request(format!("invalid header value: {error}")))?;
        request = request.header(name, value);
    }
    Ok(request)
}

/// A telephone cuts the connections of an application that is not shown, often
/// without a word: a request sent on one of them waits for its whole time
/// limit. After a silence, new ones are opened. Measured with the clock on the
/// wall: the other one stops when the telephone sleeps.
const MOBILE: bool = cfg!(any(target_os = "ios", target_os = "android"));
const SILENCE: Duration = Duration::from_secs(45);

fn slept(used: SystemTime, now: SystemTime) -> bool {
    // A clock put back says nothing: new connections are the safe answer.
    now.duration_since(used).map_or(true, |silence| silence > SILENCE)
}

/// Real client backed by wreq. Every instance shares one connection pool, so
/// a TLS handshake is only paid once per site.
pub struct WreqHttpClient {
    client: Client,
}

impl WreqHttpClient {
    pub fn new() -> Result<Self, HttpError> {
        static SHARED: Mutex<Option<(Client, SystemTime)>> = Mutex::new(None);
        static COOKIES: OnceLock<Arc<wreq::cookie::Jar>> = OnceLock::new();
        let now = SystemTime::now();
        let mut shared = SHARED.lock().unwrap_or_else(|broken| broken.into_inner());
        let client = match shared.take() {
            Some((client, used)) if !(MOBILE && slept(used, now)) => client,
            // The cookies stay, only the connections are new.
            _ => Self::build(COOKIES.get_or_init(Default::default).clone())?,
        };
        *shared = Some((client.clone(), now));
        Ok(Self { client })
    }

    /// For the public services that ask applications to say what they are,
    /// such as Wikipedia: no browser is imitated.
    pub fn application(name: &str) -> Result<Self, HttpError> {
        let client = Client::builder()
            .user_agent(name)
            .redirect(wreq::redirect::Policy::limited(5))
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(7))
            .build()
            .map_err(|e| HttpError::Init(e.to_string()))?;
        Ok(Self { client })
    }

    /// Same as [`Self::application`], but only uses IPv4. Some rotating
    /// providers answer differently over IPv6 and hand out hosts whose media
    /// edges only accept the IPv4 catalogue.
    pub fn application_ipv4(name: &str) -> Result<Self, HttpError> {
        let client = Client::builder()
            .user_agent(name)
            .local_address(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
            .redirect(wreq::redirect::Policy::limited(5))
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(7))
            .build()
            .map_err(|e| HttpError::Init(e.to_string()))?;
        Ok(Self { client })
    }

    fn build(cookies: Arc<wreq::cookie::Jar>) -> Result<Client, HttpError> {
        Client::builder()
            .emulation(Emulation::Chrome149)
            .cookie_provider(cookies)
            // wreq defaults to Policy::none() (reqwest follows by default).
            // Voe goes through a dozen throwaway hosts, and adds some regularly.
            .redirect(wreq::redirect::Policy::limited(30))
            // No call in the clients may hang a screen forever. Downloads run
            // through yt-dlp and have their own retry policy.
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(7))
            .build()
            .map_err(|e| HttpError::Init(e.to_string()))
    }

    /// Start a transfer without a global time limit. To be called from
    /// [`block_on_io`]; the caller watches for stalls.
    pub async fn open(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<StreamResponse, HttpError> {
        let mut request = self
            .client
            .get(url)
            .timeout(Duration::from_secs(12 * 60 * 60));
        request = with_headers(request, headers)?;
        let response = request
            .send()
            .await
            .map_err(|e| HttpError::Request(e.to_string()))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_ascii_lowercase()
        };
        // The size of a compressed body says nothing about the decoded one.
        let encoded = !matches!(header("content-encoding").as_str(), "" | "identity");
        Ok(StreamResponse {
            status: response.status().as_u16(),
            content_type: header("content-type"),
            headers: response
                .headers()
                .iter()
                .filter_map(|(name, value)| {
                    Some((name.to_string(), value.to_str().ok()?.to_string()))
                })
                .collect(),
            length: if encoded {
                None
            } else {
                header("content-length").parse().ok()
            },
            body: Box::pin(response.bytes_stream()),
        })
    }

    async fn send(request: wreq::RequestBuilder) -> Result<HttpResponse, HttpError> {
        let mut task = RequestTask(io_runtime()?.spawn(async move {
            let response = request
                .send()
                .await
                .map_err(|e| HttpError::Request(e.to_string()))?;
            Self::collect(response).await
        }));
        (&mut task.0)
            .await
            .map_err(|e| HttpError::Request(e.to_string()))?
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
        let req = with_headers(self.client.get(url), headers)?;
        Self::send(req).await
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
        let req = with_headers(req, headers)?;
        Self::send(req.body(body.to_owned())).await
    }
}

#[cfg(test)]
mod shared_client {
    use super::*;

    #[test]
    fn connections_are_renewed_only_after_a_silence() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(!slept(start, start));
        assert!(!slept(start, start + Duration::from_secs(40)));
        assert!(slept(start, start + Duration::from_secs(46)));
        assert!(slept(start, start - Duration::from_secs(5)));
    }

    /// A client built again must still hold what the sites gave.
    #[test]
    fn new_connections_keep_the_cookies() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for _ in 0..2 {
                let (mut link, _) = listener.accept().unwrap();
                let mut text = [0; 4096];
                let size = link.read(&mut text).unwrap();
                asked.push(String::from_utf8_lossy(&text[..size]).to_lowercase());
                link.write_all(
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: pass=42; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            }
            asked
        });
        let cookies = Arc::new(wreq::cookie::Jar::default());
        for _ in 0..2 {
            let client = WreqHttpClient { client: WreqHttpClient::build(cookies.clone()).unwrap() };
            let answer = block_on_io(async { client.open(&address, &[]).await }).unwrap();
            assert_eq!(answer.unwrap().status, 200);
        }
        let asked = server.join().unwrap();
        assert!(!asked[0].contains("pass=42"));
        assert!(asked[1].contains("pass=42"));
    }
}
