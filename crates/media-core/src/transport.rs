//! Fetches addon responses over HTTP, or from a pasted snippet.

use std::{collections::BTreeMap, fmt, time::Duration};

use async_trait::async_trait;
use percent_encoding::percent_decode_str;
use reqwest::{Response, header::CACHE_CONTROL, redirect};
use serde_json::Value;
use url::Url;

use crate::{
    input::{AddonUrl, Snippet, resource_path},
    manifest::{Manifest, ManifestError},
};

pub(crate) const USER_AGENT: &str = concat!("Streamingapp/", env!("CARGO_PKG_VERSION"));
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MANIFEST: usize = 2 * 1024 * 1024;
const MAX_REPLY: usize = 10 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

/// Deliberately carries no address: addon addresses often contain private keys.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error("The addon did not reply in time.")]
    Timeout,
    #[error("The addon replied with error {0}.")]
    Status(u16),
    #[error("The addon's reply was too large.")]
    TooLarge,
    #[error("The addon's reply could not be read.")]
    BadResponse,
    #[error("{0}")]
    NotAManifest(String),
    #[error("The addon could not be reached.")]
    Connection,
}

impl From<reqwest::Error> for TransportError {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            TransportError::Timeout
        } else {
            TransportError::Connection
        }
    }
}

impl From<ManifestError> for TransportError {
    fn from(error: ManifestError) -> Self {
        TransportError::NotAManifest(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Request {
    pub resource: String,
    pub kind: String,
    pub id: String,
    pub extra: Vec<(String, String)>,
}

impl Request {
    pub fn new(resource: &str, kind: &str, id: &str) -> Request {
        Request {
            resource: resource.to_owned(),
            kind: kind.to_owned(),
            id: id.to_owned(),
            extra: Vec::new(),
        }
    }

    fn extra(&self) -> Vec<(&str, &str)> {
        self.extra
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect()
    }
}

#[derive(Clone, PartialEq)]
pub struct Reply {
    pub body: Value,
    /// How long the addon allows reuse, if it says.
    pub max_age: Option<Duration>,
}

/// Leaves out the body, which can hold private links.
impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reply")
            .field("max_age", &self.max_age)
            .finish_non_exhaustive()
    }
}

/// Apart from the manifest, time limits are the caller's: they depend on the addon's tier.
#[async_trait]
pub trait Transport: Send + Sync {
    async fn manifest(&self) -> Result<Manifest, TransportError>;
    async fn get(&self, request: &Request) -> Result<Reply, TransportError>;
}

/// One client should be shared by all addons, so connections are reused.
pub fn http_client() -> Result<reqwest::Client, TransportError> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(redirect::Policy::limited(MAX_REDIRECTS))
        // Otherwise a redirect would send the addon's private address to the next server.
        .referer(false)
        .build()?)
}

pub struct HttpTransport {
    client: reqwest::Client,
    address: AddonUrl,
}

impl HttpTransport {
    pub fn new(client: reqwest::Client, address: AddonUrl) -> HttpTransport {
        HttpTransport { client, address }
    }

    async fn fetch(&self, url: Url, limit: usize) -> Result<(Vec<u8>, Response), TransportError> {
        let mut response = self.client.get(url).send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(TransportError::Status(status.as_u16()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > limit {
                return Err(TransportError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok((body, response))
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn manifest(&self) -> Result<Manifest, TransportError> {
        let url = Url::parse(self.address.expose()).map_err(|_| TransportError::Connection)?;
        let (body, _) = tokio::time::timeout(MANIFEST_TIMEOUT, self.fetch(url, MAX_MANIFEST))
            .await
            .map_err(|_| TransportError::Timeout)??;
        Ok(Manifest::parse(&body)?)
    }

    async fn get(&self, request: &Request) -> Result<Reply, TransportError> {
        let url = self.address.resource_url(
            &request.resource,
            &request.kind,
            &request.id,
            &request.extra(),
        );
        let (body, response) = self.fetch(url, MAX_REPLY).await?;
        Ok(Reply {
            body: serde_json::from_slice(&body).map_err(|_| TransportError::BadResponse)?,
            max_age: max_age(&response),
        })
    }
}

fn max_age(response: &Response) -> Option<Duration> {
    let header = response.headers().get(CACHE_CONTROL)?;
    let header = header.to_str().ok()?.to_ascii_lowercase();
    let directives = || header.split(',').map(str::trim);
    if directives().any(|d| d == "no-store" || d == "no-cache") {
        return Some(Duration::ZERO);
    }
    directives()
        .find_map(|d| d.strip_prefix("max-age="))
        .and_then(|seconds| seconds.parse().ok())
        .map(Duration::from_secs)
}

pub struct SnippetTransport {
    manifest: Value,
    /// Keyed by decoded path, so both `tt1:1:2` and `tt1%3A1%3A2` are found.
    responses: BTreeMap<String, Value>,
}

impl SnippetTransport {
    pub fn new(snippet: Snippet) -> SnippetTransport {
        SnippetTransport {
            manifest: snippet.manifest,
            responses: snippet
                .responses
                .into_iter()
                .map(|(path, body)| (decode(&path), body))
                .collect(),
        }
    }
}

fn decode(path: &str) -> String {
    percent_decode_str(path).decode_utf8_lossy().into_owned()
}

#[async_trait]
impl Transport for SnippetTransport {
    async fn manifest(&self) -> Result<Manifest, TransportError> {
        Ok(Manifest::from_value(&self.manifest)?)
    }

    async fn get(&self, request: &Request) -> Result<Reply, TransportError> {
        let path = resource_path(
            &request.resource,
            &request.kind,
            &request.id,
            &request.extra(),
        );
        let body = self.responses.get(&decode(&path));
        Ok(Reply {
            body: body.cloned().ok_or(TransportError::Status(404))?,
            max_age: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    use super::*;
    use crate::input::{AddonInput, parse_input};

    fn request() -> Request {
        Request::new("stream", "movie", "tt1")
    }

    async fn reply_with(template: ResponseTemplate) -> Result<Reply, TransportError> {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/key/stream/movie/tt1.json"))
            .respond_with(template)
            .mount(&server)
            .await;
        transport(&format!("{}/key/manifest.json", server.uri()))
            .get(&request())
            .await
    }

    fn transport(address: &str) -> HttpTransport {
        HttpTransport::new(http_client().unwrap(), AddonUrl::parse(address).unwrap())
    }

    #[tokio::test]
    async fn returns_json() {
        let reply = reply_with(ResponseTemplate::new(200).set_body_json(json!({"streams": []})))
            .await
            .unwrap();
        assert_eq!(reply.body, json!({"streams": []}));
        assert_eq!(reply.max_age, None);
    }

    #[tokio::test]
    async fn reports_bad_replies() {
        let html = ResponseTemplate::new(200).set_body_raw("<html>", "text/html");
        assert_eq!(
            reply_with(html).await.unwrap_err(),
            TransportError::BadResponse
        );
        assert_eq!(
            reply_with(ResponseTemplate::new(404)).await.unwrap_err(),
            TransportError::Status(404)
        );
        let huge = ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_REPLY + 1]);
        assert_eq!(
            reply_with(huge).await.unwrap_err(),
            TransportError::TooLarge
        );
    }

    #[tokio::test]
    async fn reads_cache_lifetime() {
        for (header, want) in [
            ("max-age=30", Some(30)),
            ("public, Max-Age=60, stale-if-error=5", Some(60)),
            ("no-store", Some(0)),
            ("no-cache, max-age=60", Some(0)),
            ("public", None),
        ] {
            let template = ResponseTemplate::new(200)
                .set_body_json(json!({}))
                .insert_header("cache-control", header);
            let reply = reply_with(template).await.unwrap();
            assert_eq!(reply.max_age, want.map(Duration::from_secs), "{header}");
        }
    }

    #[tokio::test]
    async fn fetches_manifest() {
        let server = MockServer::start().await;
        Mock::given(path("/good/manifest.json"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id": "a", "name": "A", "types": [], "resources": []})),
            )
            .mount(&server)
            .await;
        Mock::given(path("/other/manifest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"hello": 1})))
            .mount(&server)
            .await;
        let good = transport(&format!("{}/good", server.uri()))
            .manifest()
            .await;
        assert_eq!(good.unwrap().name, "A");
        let other = transport(&format!("{}/other", server.uri()))
            .manifest()
            .await;
        assert!(matches!(other, Err(TransportError::NotAManifest(_))));
    }

    #[tokio::test]
    async fn connection_error_hides_key() {
        let error = transport("http://127.0.0.1:1/SECRET/manifest.json")
            .manifest()
            .await
            .unwrap_err();
        assert_eq!(error, TransportError::Connection);
        assert!(!format!("{error} {error:?}").contains("SECRET"));
    }

    #[tokio::test]
    async fn snippet_answers_from_its_own_responses() {
        let text = json!({
            "manifest": {"id": "a", "name": "A", "types": ["movie"], "resources": ["stream"]},
            "responses": {"/stream/movie/tt1.json": {"streams": []}, "/stream/series/tt1:1:2.json": {"x": 1}}
        });
        let Ok(AddonInput::Snippet(snippet)) = parse_input(&text.to_string()) else {
            panic!()
        };
        let t = SnippetTransport::new(snippet);
        assert_eq!(t.manifest().await.unwrap().id, "a");
        assert_eq!(
            t.get(&request()).await.unwrap().body,
            json!({"streams": []})
        );
        let episode = Request::new("stream", "series", "tt1:1:2");
        assert_eq!(t.get(&episode).await.unwrap().body, json!({"x": 1}));
        let absent = Request::new("stream", "movie", "tt2");
        assert_eq!(
            t.get(&absent).await.unwrap_err(),
            TransportError::Status(404)
        );
    }

    #[tokio::test]
    async fn redirects_do_not_reveal_the_addon_address() {
        let target = MockServer::start().await;
        Mock::given(path("/moved"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&target)
            .await;
        let moved = format!("{}/moved", target.uri());
        reply_with(ResponseTemplate::new(302).insert_header("location", moved.as_str()))
            .await
            .unwrap();
        let received = target.received_requests().await.unwrap();
        assert_eq!(received.len(), 1);
        assert!(received[0].headers.get("referer").is_none());
    }

    #[test]
    fn printing_a_reply_hides_its_body() {
        let reply = Reply {
            body: json!({"streams": [{"url": "https://SECRET"}]}),
            max_age: None,
        };
        assert!(!format!("{reply:?}").contains("SECRET"));
    }
}
