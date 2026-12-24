//! Checks that a link answers, with one small request, before the player needs it.

use std::{fmt, io, time::Duration};

use async_trait::async_trait;
use reqwest::{
    Client, Response,
    header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, LOCATION, RANGE},
    redirect,
};
use tokio::time::{Instant, timeout};
use url::Url;

use crate::{player::FailReason, transport::USER_AGENT};

const LIMIT: Duration = Duration::from_secs(2);
const MAX_REDIRECTS: usize = 5;

#[derive(Clone, PartialEq)]
pub struct ProbeOk {
    pub ms: u32,
    /// Where the redirects ended.
    pub resolved: Url,
    /// Whether the addon's headers may be sent to `resolved`. They are meant for the
    /// server the addon named, so another one must not receive them.
    pub keeps_headers: bool,
}

impl fmt::Debug for ProbeOk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = self.resolved.host_str().unwrap_or("");
        write!(f, "ProbeOk({host}, {} ms)", self.ms)
    }
}

#[async_trait]
pub trait Prober: Send + Sync {
    async fn probe(&self, url: &Url, headers: &[(String, String)]) -> Result<ProbeOk, FailReason>;
}

pub struct HttpProber {
    client: Client,
}

impl HttpProber {
    pub fn new() -> Result<HttpProber, FailReason> {
        let client = Client::builder()
            .user_agent(USER_AGENT)
            // Followed here instead, to decide at each step whether headers may go along.
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|_| FailReason::Unknown)?;
        Ok(HttpProber { client })
    }

    async fn follow(&self, url: &Url, headers: HeaderMap) -> Result<(Url, bool), FailReason> {
        let mut url = url.clone();
        let mut keeps_headers = true;
        for _ in 0..=MAX_REDIRECTS {
            let mut request = self.client.get(url.clone()).header(RANGE, "bytes=0-1024");
            if keeps_headers {
                request = request.headers(headers.clone());
            }
            let response = request.send().await.map_err(|e| reason(&e))?;
            if !response.status().is_redirection() {
                check(response).await?;
                return Ok((url, keeps_headers));
            }
            let next = response
                .headers()
                .get(LOCATION)
                .and_then(|location| url.join(location.to_str().ok()?).ok())
                .filter(|next| matches!(next.scheme(), "http" | "https"))
                .ok_or(FailReason::HttpStatus(response.status().as_u16()))?;
            keeps_headers = keeps_headers && same_server(&url, &next);
            url = next;
        }
        Err(FailReason::Unknown)
    }
}

#[async_trait]
impl Prober for HttpProber {
    async fn probe(&self, url: &Url, headers: &[(String, String)]) -> Result<ProbeOk, FailReason> {
        let headers = headers
            .iter()
            .filter_map(|(name, value)| {
                Some((
                    HeaderName::from_bytes(name.as_bytes()).ok()?,
                    HeaderValue::from_str(value).ok()?,
                ))
            })
            .collect();
        let started = Instant::now();
        let (resolved, keeps_headers) = timeout(LIMIT, self.follow(url, headers))
            .await
            .map_err(|_| FailReason::TimedOut)??;
        Ok(ProbeOk {
            ms: u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
            resolved,
            keeps_headers,
        })
    }
}

/// Reads only the first piece of the body, then drops the connection.
async fn check(mut response: Response) -> Result<(), FailReason> {
    if !response.status().is_success() {
        return Err(FailReason::HttpStatus(response.status().as_u16()));
    }
    let kind = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    // Login and error pages often arrive with a successful status.
    if ["text/html", "application/xhtml", "application/json"]
        .iter()
        .any(|page| kind.starts_with(page))
    {
        return Err(FailReason::NotVideo);
    }
    let start = response.chunk().await.map_err(|e| reason(&e))?;
    match start {
        Some(start) if !is_page(&start) => Ok(()),
        _ => Err(FailReason::NotVideo),
    }
}

/// Some servers send a page without saying so.
fn is_page(start: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&start[..start.len().min(64)]).to_ascii_lowercase();
    let start = start.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    start.starts_with("<!doctype") || start.starts_with("<html")
}

/// A switch from http to https on the same host still counts.
fn same_server(from: &Url, to: &Url) -> bool {
    let secured = from.scheme() == "http"
        && to.scheme() == "https"
        && from.port().is_none()
        && to.port().is_none();
    from.origin() == to.origin() || (secured && from.host() == to.host())
}

fn reason(error: &reqwest::Error) -> FailReason {
    if error.is_timeout() {
        return FailReason::TimedOut;
    }
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = cause {
        if let Some(io) = error.downcast_ref::<io::Error>()
            && io.kind() == io::ErrorKind::ConnectionRefused
        {
            return FailReason::Refused;
        }
        if error.to_string() == "dns error" {
            return FailReason::HostNotFound;
        }
        cause = error.source();
    }
    FailReason::Unknown
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

    use super::*;

    async fn server(at: &str, template: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(path(at))
            .respond_with(template)
            .mount(&server)
            .await;
        server
    }

    fn url(server: &MockServer, path: &str) -> Url {
        format!("{}{path}", server.uri()).parse().unwrap()
    }

    fn header() -> Vec<(String, String)> {
        vec![("X-Token".into(), "SECRET".into())]
    }

    async fn probe(url: &Url) -> Result<ProbeOk, FailReason> {
        HttpProber::new().unwrap().probe(url, &header()).await
    }

    #[tokio::test]
    async fn range_request_succeeds() {
        let server = server("/v", ResponseTemplate::new(206).set_body_bytes([0; 1025])).await;
        let ok = probe(&url(&server, "/v")).await.unwrap();
        assert_eq!(ok.resolved, url(&server, "/v"));
        assert!(ok.keeps_headers);
        let sent = &server.received_requests().await.unwrap()[0];
        assert_eq!(sent.headers["range"], "bytes=0-1024");
        assert_eq!(sent.headers["x-token"], "SECRET");
    }

    #[tokio::test]
    async fn headers_stay_on_their_host() {
        let target = server("/final", ResponseTemplate::new(206).set_body_string("x")).await;
        let final_url = url(&target, "/final");
        let moved = ResponseTemplate::new(302).insert_header("location", final_url.as_str());
        let first = server("/start", moved).await;
        let ok = probe(&url(&first, "/start")).await.unwrap();
        assert_eq!(ok.resolved, final_url);
        assert!(!ok.keeps_headers);
        let first = &first.received_requests().await.unwrap()[0];
        assert_eq!(first.headers["x-token"], "SECRET");
        let last = &target.received_requests().await.unwrap()[0];
        assert!(!last.headers.contains_key("x-token"));
        assert!(!last.headers.contains_key("referer"));
        assert_eq!(last.headers["range"], "bytes=0-1024");
    }

    #[tokio::test]
    async fn follows_relative_redirects_up_to_five() {
        let server = MockServer::start().await;
        for n in 0..6 {
            Mock::given(path(format!("/{n}")))
                .respond_with(
                    ResponseTemplate::new(307).insert_header("location", format!("/{}", n + 1)),
                )
                .mount(&server)
                .await;
        }
        Mock::given(path("/6"))
            .respond_with(ResponseTemplate::new(200).set_body_string("x"))
            .mount(&server)
            .await;
        let ok = probe(&url(&server, "/1")).await.unwrap();
        assert_eq!(ok.resolved, url(&server, "/6"));
        assert!(ok.keeps_headers);
        assert!(probe(&url(&server, "/0")).await.is_err());
    }

    #[tokio::test]
    async fn refuses_redirects_to_other_schemes() {
        let moved = ResponseTemplate::new(302).insert_header("location", "file:///etc/passwd");
        let server = server("/v", moved).await;
        assert!(probe(&url(&server, "/v")).await.is_err());
    }

    /// Accepts one connection, sends `head`, then `chunk` forever.
    async fn raw_server(head: &'static str, chunk: &'static [u8]) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await;
            let _ = stream.write_all(head.as_bytes()).await;
            if chunk.is_empty() {
                std::future::pending::<()>().await;
            }
            while stream.write_all(chunk).await.is_ok() {}
        });
        format!("http://127.0.0.1:{port}/SECRET").parse().unwrap()
    }

    #[tokio::test]
    async fn server_ignoring_range_is_ok() {
        let url = raw_server("HTTP/1.1 200 OK\r\n\r\n", &[7; 8192]).await;
        let started = Instant::now();
        assert!(probe(&url).await.is_ok());
        assert!(started.elapsed().as_millis() < 1000);
    }

    #[tokio::test]
    async fn bad_status_fails() {
        for status in [403, 404, 500] {
            let server = server("/v", ResponseTemplate::new(status)).await;
            let error = probe(&url(&server, "/v")).await.unwrap_err();
            assert_eq!(error, FailReason::HttpStatus(status));
        }
    }

    #[tokio::test]
    async fn web_page_fails() {
        for (kind, ok) in [
            ("text/html; charset=utf-8", false),
            ("Text/HTML", false),
            ("application/xhtml+xml", false),
            ("application/json", false),
            ("application/vnd.apple.mpegurl", true),
            ("application/octet-stream", true),
            ("video/mp4", true),
            ("text/plain", true),
        ] {
            let body = ResponseTemplate::new(200).set_body_raw("x", kind);
            let server = server("/v", body).await;
            let result = probe(&url(&server, "/v")).await;
            assert_eq!(result.is_ok(), ok, "{kind}");
            if !ok {
                assert_eq!(result.unwrap_err(), FailReason::NotVideo);
            }
        }
        let url = raw_server("HTTP/1.1 200 OK\r\n\r\n", b"x").await;
        assert!(probe(&url).await.is_ok(), "no content type");
    }

    #[tokio::test]
    async fn empty_reply_fails() {
        let server = server("/v", ResponseTemplate::new(200)).await;
        let result = probe(&url(&server, "/v")).await;
        assert_eq!(result.unwrap_err(), FailReason::NotVideo);
    }

    #[tokio::test]
    async fn unlabelled_page_fails() {
        for kind in ["text/plain", "application/octet-stream"] {
            for page in ["<!DOCTYPE html><p>", "\u{feff}\n <HTML><p>"] {
                let body = ResponseTemplate::new(200).set_body_raw(page, kind);
                let server = server("/v", body).await;
                let result = probe(&url(&server, "/v")).await;
                assert_eq!(result.unwrap_err(), FailReason::NotVideo, "{kind} {page}");
            }
        }
    }

    #[tokio::test]
    async fn slow_server_fails() {
        for head in ["", "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n"] {
            let url = raw_server(head, b"").await;
            let started = Instant::now();
            assert_eq!(probe(&url).await.unwrap_err(), FailReason::TimedOut);
            let ms = started.elapsed().as_millis();
            assert!((1900..2500).contains(&ms), "{ms}");
        }
    }

    #[tokio::test]
    async fn unknown_host_is_named_as_the_cause() {
        let url = "http://no-such.invalid/v".parse().unwrap();
        assert_eq!(probe(&url).await.unwrap_err(), FailReason::HostNotFound);
    }

    #[test]
    fn headers_follow_only_to_the_same_server() {
        for (from, to, want) in [
            ("https://a.example/1", "https://a.example/2", true),
            ("http://a.example/1", "https://a.example/1", true),
            ("https://a.example/1", "http://a.example/1", false),
            ("https://a.example/1", "https://b.example/1", false),
            ("https://a.example/1", "https://a.example:8443/1", false),
        ] {
            let (from, to) = (from.parse().unwrap(), to.parse().unwrap());
            assert_eq!(same_server(&from, &to), want, "{from} {to}");
        }
    }

    #[tokio::test]
    async fn unreachable_server_fails_without_showing_the_address() {
        let url = "http://127.0.0.1:1/SECRET".parse().unwrap();
        let error = probe(&url).await.unwrap_err();
        // Windows retries for about two seconds before it reports a refusal, which is also
        // the probe's limit.
        let slow = cfg!(windows) && error == FailReason::TimedOut;
        assert!(error == FailReason::Refused || slow, "{error:?}");
        let ok = ProbeOk {
            ms: 1,
            resolved: url,
            keeps_headers: true,
        };
        assert!(!format!("{ok:?}").contains("SECRET"));
    }
}
