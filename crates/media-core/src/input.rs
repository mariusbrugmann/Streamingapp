//! Turns what a user pastes into an addon address or a self-contained JSON snippet.

use std::{collections::BTreeMap, fmt};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::{Host, Url};

/// Everything JavaScript's `encodeURIComponent` escapes, which addons expect.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

const MANIFEST: &str = "/manifest.json";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InputError {
    #[error("Paste an addon link or JSON.")]
    Empty,
    #[error("That is not a valid address.")]
    BadAddress,
    #[error("Addon links must start with https:// or stremio://.")]
    UnsupportedScheme,
    #[error("This link is not encrypted. Plain http is only allowed on your own network.")]
    InsecurePublicAddress,
    #[error("That JSON could not be read: {0}")]
    BadJson(String),
    #[error("This manifest does not say where the addon is. Paste the addon's link instead.")]
    ManifestHasNoAddress,
}

/// The address of an addon's manifest. It often contains private keys, so printing it
/// shows only the host. Use [`AddonUrl::expose`] where the real address is needed.
#[derive(Clone, PartialEq, Eq)]
pub struct AddonUrl(Url);

impl AddonUrl {
    pub fn parse(text: &str) -> Result<AddonUrl, InputError> {
        // Copying from a web page or chat can add these; none belongs in an address.
        let text: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '\u{200b}'..='\u{200d}' | '\u{feff}'))
            .collect();
        let text = text.trim_matches(['"', '\'']);
        if text.is_empty() {
            return Err(InputError::Empty);
        }
        // Swapped before parsing: the URL standard forbids changing `stremio` to `https`.
        let (is_stremio, text) = match text.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("stremio") => {
                (true, format!("https://{rest}"))
            }
            _ => (false, text.to_owned()),
        };
        let mut url = Url::parse(&text).map_err(|_| InputError::BadAddress)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(InputError::UnsupportedScheme);
        }
        let private = is_private(&url);
        if is_stremio && private {
            // Addons on the user's own machine or network rarely have a certificate.
            url.set_scheme("http")
                .map_err(|()| InputError::BadAddress)?;
        }
        if url.scheme() == "http" && !private {
            return Err(InputError::InsecurePublicAddress);
        }
        url.set_fragment(None);
        let path = url.path().trim_end_matches('/');
        let base = path
            .strip_suffix(MANIFEST)
            .or_else(|| path.strip_suffix("/configure"))
            .unwrap_or(path);
        let path = format!("{base}{MANIFEST}");
        url.set_path(&path);
        Ok(AddonUrl(url))
    }

    /// The full address, including any private key. Never log or display it.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }

    pub fn redacted(&self) -> String {
        let host = self.0.host_str().unwrap_or("");
        format!("{}://{host}/…{MANIFEST}", self.0.scheme())
    }

    pub fn resource_url(
        &self,
        resource: &str,
        kind: &str,
        id: &str,
        extra: &[(&str, &str)],
    ) -> Url {
        self.sibling(&resource_path(resource, kind, id, extra))
    }

    pub fn configure_url(&self) -> Url {
        self.sibling("/configure")
    }

    pub fn is_insecure(&self) -> bool {
        self.0.scheme() == "http"
    }

    fn sibling(&self, path: &str) -> Url {
        let base = self.0.path().trim_end_matches(MANIFEST);
        let mut url = self.0.clone();
        url.set_path(&format!("{base}{path}"));
        url
    }
}

impl fmt::Display for AddonUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.redacted())
    }
}

impl fmt::Debug for AddonUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AddonUrl({self})")
    }
}

/// The protocol's request path, such as `/catalog/movie/top/skip=100.json`.
pub fn resource_path(resource: &str, kind: &str, id: &str, extra: &[(&str, &str)]) -> String {
    let encode = |text: &str| utf8_percent_encode(text, COMPONENT).to_string();
    let mut path = format!("/{}/{}/{}", encode(resource), encode(kind), encode(id));
    if !extra.is_empty() {
        let pairs: Vec<String> = extra
            .iter()
            .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
            .collect();
        path.push('/');
        path.push_str(&pairs.join("&"));
    }
    path.push_str(".json");
    path
}

/// Endings that never lead to the internet, so nobody can get a certificate for them.
const HOME_ENDINGS: [&str; 5] = [".localhost", ".local", ".lan", ".home.arpa", ".internal"];

fn is_private(url: &Url) -> bool {
    match url.host() {
        // A name without a dot can only be this computer or one in the same network.
        Some(Host::Domain(name)) => {
            !name.contains('.') || HOME_ENDINGS.iter().any(|ending| name.ends_with(ending))
        }
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Some(Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        None => false,
    }
}

/// An addon pasted as JSON, with its answers included. Keys are request paths.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Snippet {
    pub manifest: Value,
    #[serde(default)]
    pub responses: BTreeMap<String, Value>,
}

/// Leaves out the content, which can hold private links.
impl fmt::Debug for Snippet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Snippet({} responses)", self.responses.len())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AddonInput {
    Url(AddonUrl),
    Snippet(Snippet),
}

pub fn parse_input(text: &str) -> Result<AddonInput, InputError> {
    let text = text.trim();
    if !text.starts_with('{') {
        return AddonUrl::parse(text).map(AddonInput::Url);
    }
    // The parser's own messages can quote the pasted text, which may be private.
    let value: Value = serde_json::from_str(text).map_err(|e| {
        InputError::BadJson(format!(
            "there is a mistake at line {}, column {}.",
            e.line(),
            e.column()
        ))
    })?;
    if value.get("manifest").is_some_and(Value::is_object) {
        return serde_json::from_value(value)
            .map(AddonInput::Snippet)
            .map_err(|_| InputError::BadJson("\"responses\" must be an object.".to_owned()));
    }
    match value.get("transportUrl").and_then(Value::as_str) {
        Some(address) => AddonUrl::parse(address).map(AddonInput::Url),
        None => Err(InputError::ManifestHasNoAddress),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_addresses() {
        for (input, want) in [
            (
                "stremio://a.example/x/manifest.json",
                "https://a.example/x/manifest.json",
            ),
            ("https://a.example", "https://a.example/manifest.json"),
            (
                "https://a.example/key/",
                "https://a.example/key/manifest.json",
            ),
            (
                " https://a.example/key/configure \n",
                "https://a.example/key/manifest.json",
            ),
            (
                "https://a.example/manifest.json?k=1",
                "https://a.example/manifest.json?k=1",
            ),
            (
                "https://a.example/manifest.json#x",
                "https://a.example/manifest.json",
            ),
            (
                "stremio://127.0.0.1:7000/manifest.json",
                "http://127.0.0.1:7000/manifest.json",
            ),
            (
                "http://192.168.1.5:7000",
                "http://192.168.1.5:7000/manifest.json",
            ),
            ("http://[::1]:7000", "http://[::1]:7000/manifest.json"),
            (
                "http://localhost:7000",
                "http://localhost:7000/manifest.json",
            ),
        ] {
            assert_eq!(AddonUrl::parse(input).unwrap().expose(), want, "{input}");
        }
    }

    #[test]
    fn rejects_bad_addresses() {
        for (input, want) in [
            ("", InputError::Empty),
            ("  \n", InputError::Empty),
            ("ftp://a.example", InputError::UnsupportedScheme),
            ("file:///x", InputError::UnsupportedScheme),
            ("http://a.example", InputError::InsecurePublicAddress),
            ("http://172.32.0.1", InputError::InsecurePublicAddress),
            ("https://", InputError::BadAddress),
            ("a.example", InputError::BadAddress),
        ] {
            assert_eq!(AddonUrl::parse(input).unwrap_err(), want, "{input}");
        }
    }

    #[test]
    fn names_of_the_home_network_need_no_certificate() {
        for input in [
            "http://nas.local/",
            "http://nas:7000/",
            "http://box.lan/",
            "http://a.home.arpa/",
            "http://x.internal/",
            "http://NAS.Local/",
            "stremio://nas.local/",
        ] {
            let url = AddonUrl::parse(input).unwrap();
            assert!(url.is_insecure(), "{input}");
        }
        for input in [
            "http://nas.local.example/",
            "http://addon.example/",
            "http://local.example/",
        ] {
            let refused = AddonUrl::parse(input).unwrap_err();
            assert_eq!(refused, InputError::InsecurePublicAddress, "{input}");
        }
    }

    #[test]
    fn builds_resource_addresses() {
        let u = AddonUrl::parse("https://a.example/key/manifest.json?k=1").unwrap();
        assert_eq!(
            u.resource_url("stream", "series", "tt1:1:2", &[]).as_str(),
            "https://a.example/key/stream/series/tt1%3A1%3A2.json?k=1"
        );
        assert_eq!(
            u.resource_url(
                "catalog",
                "movie",
                "top",
                &[("search", "game of thrones"), ("skip", "100")]
            )
            .as_str(),
            "https://a.example/key/catalog/movie/top/search=game%20of%20thrones&skip=100.json?k=1"
        );
        assert!(
            u.resource_url("meta", "movie", "a/../b", &[])
                .as_str()
                .contains("a%2F..%2Fb.json")
        );
        assert_eq!(
            u.configure_url().as_str(),
            "https://a.example/key/configure?k=1"
        );
    }

    #[test]
    fn never_prints_key() {
        let u = AddonUrl::parse("https://a.example/SECRET/manifest.json?t=SECRET").unwrap();
        assert_eq!(format!("{u}"), "https://a.example/…/manifest.json");
        assert!(!format!("{u:?}").contains("SECRET"));
        let with_login = AddonUrl::parse("https://SECRET:SECRET@a.example/").unwrap();
        assert_eq!(with_login.redacted(), "https://a.example/…/manifest.json");
    }

    #[test]
    fn reads_json() {
        assert!(matches!(
            parse_input(r#" {"manifest":{},"responses":{}}"#),
            Ok(AddonInput::Snippet(_))
        ));
        match parse_input(r#"{"id":"x","transportUrl":"https://a.example"}"#) {
            Ok(AddonInput::Url(u)) => assert_eq!(u.expose(), "https://a.example/manifest.json"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse_input(r#"{"id":"x"}"#).unwrap_err(),
            InputError::ManifestHasNoAddress
        );
        assert!(matches!(parse_input("{oops"), Err(InputError::BadJson(_))));
        assert!(matches!(
            parse_input("https://a.example"),
            Ok(AddonInput::Url(_))
        ));
    }

    #[test]
    fn ignores_spaces_and_quotes_added_by_copying() {
        for text in [
            "https://a.example/key/ manifest.json",
            "\"https://a.example/key/manifest.json\"",
            "\u{200b}https://a.example/key/\u{feff}configure",
        ] {
            let url = AddonUrl::parse(text).unwrap();
            assert_eq!(
                url.expose(),
                "https://a.example/key/manifest.json",
                "{text}"
            );
        }
    }

    #[test]
    fn json_never_prints_pasted_values() {
        let bad = parse_input(r#"{"manifest": {}, "responses": "https://SECRET"}"#).unwrap_err();
        assert!(!format!("{bad} {bad:?}").contains("SECRET"), "{bad}");
        let good = parse_input(r#"{"manifest": {"x": "SECRET"}, "responses": {"/a": "SECRET"}}"#);
        assert!(!format!("{good:?}").contains("SECRET"));
    }
}
