//! What addons return. One malformed item never discards the rest of a response.

use std::fmt;

use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::{json, transport::TransportError};

#[derive(Clone, PartialEq)]
pub enum StreamSource {
    Direct {
        url: Url,
        headers: Vec<(String, String)>,
    },
    Torrent {
        info_hash: String,
        file_idx: Option<u32>,
        trackers: Vec<String>,
    },
    YouTube {
        id: String,
    },
    External {
        url: Url,
    },
    Unsupported {
        reason: &'static str,
    },
}

impl StreamSource {
    /// The server a direct link points to.
    pub fn host(&self) -> Option<&str> {
        match self {
            StreamSource::Direct { url, .. } => url.host_str(),
            _ => None,
        }
    }
}

/// Stream addresses and headers can carry private keys, so only hosts are printed.
impl fmt::Debug for StreamSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = |url: &Url| url.host_str().unwrap_or("").to_owned();
        match self {
            StreamSource::Direct { url, headers } => {
                write!(f, "Direct({}, {} headers)", host(url), headers.len())
            }
            StreamSource::Torrent {
                info_hash,
                file_idx,
                ..
            } => write!(f, "Torrent({info_hash}, {file_idx:?})"),
            StreamSource::YouTube { id } => write!(f, "YouTube({id})"),
            StreamSource::External { url } => write!(f, "External({})", host(url)),
            StreamSource::Unsupported { reason } => write!(f, "Unsupported({reason})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawStream {
    pub source: StreamSource,
    pub name: Option<String>,
    pub description: Option<String>,
    pub filename: Option<String>,
    pub video_size: Option<u64>,
    pub video_hash: Option<String>,
    pub binge_group: Option<String>,
    pub subtitles: Vec<Subtitle>,
}

#[derive(Clone, PartialEq)]
pub struct Subtitle {
    pub id: String,
    pub url: Url,
    pub lang: String,
    pub label: Option<String>,
}

impl fmt::Debug for Subtitle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = self.url.host_str().unwrap_or("");
        write!(f, "Subtitle({}, {}, {host})", self.id, self.lang)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PosterShape {
    Poster,
    Square,
    Landscape,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaPreview {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    pub poster_shape: PosterShape,
    pub release_info: Option<String>,
    pub imdb_rating: Option<String>,
    pub genres: Vec<String>,
    pub description: Option<String>,
}

impl From<MetaPreview> for Meta {
    fn from(preview: MetaPreview) -> Meta {
        Meta {
            preview,
            background: None,
            logo: None,
            runtime: None,
            cast: Vec::new(),
            directors: Vec::new(),
            country: None,
            language: None,
            awards: None,
            links: Vec::new(),
            trailers: Vec::new(),
            videos: Vec::new(),
            default_video_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub preview: MetaPreview,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub runtime: Option<String>,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub country: Option<String>,
    pub language: Option<String>,
    pub awards: Option<String>,
    pub links: Vec<MetaLink>,
    /// YouTube video IDs.
    pub trailers: Vec<String>,
    pub videos: Vec<Video>,
    /// The video to play when the title is opened, according to the addon.
    pub default_video_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MetaLink {
    pub name: String,
    pub category: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub released: Option<String>,
    pub thumbnail: Option<String>,
    pub overview: Option<String>,
    /// When present, the protocol says no other addon should be asked for streams.
    pub streams: Option<Vec<RawStream>>,
}

pub fn parse_streams(value: &Value) -> Result<Vec<RawStream>, TransportError> {
    items(value, "streams", read_stream)
}

pub fn parse_catalog(value: &Value) -> Result<Vec<MetaPreview>, TransportError> {
    items(value, "metas", read_preview)
}

pub fn parse_subtitles(value: &Value) -> Result<Vec<Subtitle>, TransportError> {
    let mut index = 0;
    items(value, "subtitles", |item| {
        index += 1;
        read_subtitle(item, index)
    })
}

/// `None` when the addon knows nothing about the title.
pub fn parse_meta(value: &Value) -> Result<Option<Meta>, TransportError> {
    if !value.is_object() {
        return Err(TransportError::BadResponse);
    }
    // The protocol document shows a list here, while addons return a single object.
    Ok(match &value["meta"] {
        Value::Array(metas) => metas.iter().find_map(read_meta),
        meta => read_meta(meta),
    })
}

fn items<T>(
    value: &Value,
    key: &str,
    read: impl FnMut(&Value) -> Option<T>,
) -> Result<Vec<T>, TransportError> {
    let object = value.as_object().ok_or(TransportError::BadResponse)?;
    match object.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => Ok(list.iter().filter_map(read).collect()),
        Some(_) => Err(TransportError::BadResponse),
    }
}

fn web_url(text: &str) -> Option<Url> {
    Url::parse(text)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
}

/// The ID of a YouTube video, when it can only be that: it becomes part of an address.
pub fn youtube_id(text: &str) -> Option<String> {
    let usual = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
    (text.len() == 11 && text.bytes().all(usual)).then(|| text.to_owned())
}

fn read_stream(item: &Value) -> Option<RawStream> {
    let hints = &item["behaviorHints"];
    Some(RawStream {
        source: read_source(item, hints)?,
        name: json::string(item, "name"),
        description: json::string(item, "description").or_else(|| json::string(item, "title")),
        filename: json::string(hints, "filename"),
        video_size: json::number(hints, "videoSize").filter(|size| *size > 0),
        video_hash: json::string(hints, "videoHash"),
        binge_group: json::string(hints, "bingeGroup"),
        subtitles: parse_subtitles(item).unwrap_or_default(),
    })
}

fn read_source(item: &Value, hints: &Value) -> Option<StreamSource> {
    if let Some(address) = json::string(item, "url") {
        let unsupported = StreamSource::Unsupported {
            reason: "This type of address is not supported.",
        };
        // An address that does not parse at all is a mistake, not an unsupported kind.
        Url::parse(&address).ok()?;
        return Some(
            web_url(&address).map_or(unsupported, |url| StreamSource::Direct {
                url,
                headers: read_headers(&hints["proxyHeaders"]["request"]),
            }),
        );
    }
    if let Some(hash) = json::string(item, "infoHash") {
        let valid = hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        return valid.then(|| StreamSource::Torrent {
            info_hash: hash.to_ascii_lowercase(),
            file_idx: json::number(item, "fileIdx"),
            trackers: json::list(item, "sources", |source| {
                Some(source.as_str()?.strip_prefix("tracker:")?.to_owned())
            })
            .unwrap_or_default(),
        });
    }
    if let Some(id) = json::string(item, "ytId") {
        let unsupported = StreamSource::Unsupported {
            reason: "This is not a valid YouTube video.",
        };
        return Some(youtube_id(&id).map_or(unsupported, |id| StreamSource::YouTube { id }));
    }
    if let Some(address) = json::string(item, "externalUrl") {
        return Some(web_url(&address).map_or(
            StreamSource::Unsupported {
                reason: "This link opens a page in another app.",
            },
            |url| StreamSource::External { url },
        ));
    }
    if item.get("nzbUrl").is_some() {
        return Some(StreamSource::Unsupported {
            reason: "Usenet sources are not supported.",
        });
    }
    ["rarUrls", "zipUrls", "7zipUrls", "tgzUrls", "tarUrls"]
        .iter()
        .any(|key| item.get(key).is_some())
        .then_some(StreamSource::Unsupported {
            reason: "Sources inside archives are not supported.",
        })
}

fn read_headers(headers: &Value) -> Vec<(String, String)> {
    let safe = |text: &str| !text.contains(['\r', '\n', '\0']);
    headers
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
        .filter(|(name, value)| safe(name) && safe(value))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn read_subtitle(item: &Value, index: usize) -> Option<Subtitle> {
    Some(Subtitle {
        url: web_url(&json::string(item, "url")?)?,
        id: json::text(item, "id").unwrap_or_else(|| index.to_string()),
        lang: json::string(item, "lang").unwrap_or_default(),
        label: json::string(item, "label"),
    })
}

fn read_preview(item: &Value) -> Option<MetaPreview> {
    Some(MetaPreview {
        id: json::string(item, "id")?,
        kind: json::string(item, "type")?,
        name: json::string(item, "name")?,
        poster: json::string(item, "poster"),
        poster_shape: match item["posterShape"].as_str() {
            Some("square") => PosterShape::Square,
            Some("landscape") => PosterShape::Landscape,
            _ => PosterShape::Poster,
        },
        release_info: json::text(item, "releaseInfo"),
        imdb_rating: json::text(item, "imdbRating"),
        genres: json::strings(item, "genres").unwrap_or_default(),
        description: json::string(item, "description"),
    })
}

fn read_meta(item: &Value) -> Option<Meta> {
    Some(Meta {
        preview: read_preview(item)?,
        background: json::string(item, "background"),
        logo: json::string(item, "logo"),
        runtime: json::text(item, "runtime"),
        cast: json::strings(item, "cast").unwrap_or_default(),
        directors: json::strings(item, "director").unwrap_or_default(),
        country: json::string(item, "country"),
        language: json::string(item, "language"),
        awards: json::string(item, "awards"),
        links: json::list(item, "links", |link| {
            Some(MetaLink {
                name: json::string(link, "name")?,
                category: json::string(link, "category")?,
                url: json::string(link, "url")?,
            })
        })
        .unwrap_or_default(),
        trailers: json::list(item, "trailers", |trailer| {
            let id = json::string(trailer, "source").or_else(|| json::string(trailer, "ytId"));
            youtube_id(&id?)
        })
        .unwrap_or_default(),
        videos: json::list(item, "videos", read_video).unwrap_or_default(),
        default_video_id: json::string(&item["behaviorHints"], "defaultVideoId"),
    })
}

pub(crate) fn read_video(item: &Value) -> Option<Video> {
    let id = json::string(item, "id")?;
    Some(Video {
        title: json::string(item, "title")
            .or_else(|| json::string(item, "name"))
            .unwrap_or_else(|| id.clone()),
        season: json::number(item, "season"),
        episode: json::number(item, "episode"),
        released: json::string(item, "released"),
        thumbnail: json::string(item, "thumbnail"),
        overview: json::string(item, "overview"),
        streams: json::list(item, "streams", read_stream),
        id,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn one(stream: Value) -> RawStream {
        let mut streams = parse_streams(&json!({"streams": [stream]})).unwrap();
        assert_eq!(streams.len(), 1);
        streams.remove(0)
    }

    #[test]
    fn recognises_each_kind_of_stream() {
        let hash = "ABCDEF0123456789abcdef0123456789abcdef01";
        assert!(matches!(
            one(json!({"url": "https://a.example/v.mkv"})).source,
            StreamSource::Direct { url, headers } if url.path() == "/v.mkv" && headers.is_empty()
        ));
        assert_eq!(
            one(json!({"infoHash": hash, "fileIdx": 2,
                "sources": ["tracker:udp://t.example:80", "dht:abc", 5]}))
            .source,
            StreamSource::Torrent {
                info_hash: hash.to_lowercase(),
                file_idx: Some(2),
                trackers: vec!["udp://t.example:80".into()],
            }
        );
        assert_eq!(
            one(json!({"ytId": "abcdefghijk"})).source,
            StreamSource::YouTube {
                id: "abcdefghijk".into()
            }
        );
        assert!(matches!(
            one(json!({"externalUrl": "https://shop.example/x"})).source,
            StreamSource::External { .. }
        ));
    }

    #[test]
    fn marks_what_cannot_be_played() {
        for stream in [
            json!({"nzbUrl": "https://a.example/x.nzb"}),
            json!({"rarUrls": [{"url": "https://a.example/x.rar"}]}),
            json!({"zipUrls": []}),
            json!({"7zipUrls": []}),
            json!({"tgzUrls": []}),
            json!({"tarUrls": []}),
            json!({"url": "ftp://a.example/x.mkv"}),
            json!({"url": "rtmp://a.example/live"}),
            json!({"url": "file:///etc/passwd"}),
            json!({"externalUrl": "stremio:///detail/movie/tt1"}),
        ] {
            assert!(
                matches!(one(stream.clone()).source, StreamSource::Unsupported { .. }),
                "{stream}"
            );
        }
    }

    #[test]
    fn reads_text_hints_and_subtitles() {
        let s = one(json!({
            "url": "https://a.example/v", "name": "1080p", "title": "old text",
            "subtitles": [{"id": "1", "url": "https://a.example/s.srt", "lang": "eng", "label": "CC"}, {"id": "2"}],
            "behaviorHints": {"filename": "f.mkv", "videoSize": 5, "videoHash": "h", "bingeGroup": "g",
                "proxyHeaders": {"request": {"User-Agent": "x", "Bad": "a\r\nInjected: 1", "Num": 1}}}
        }));
        assert_eq!(s.name.as_deref(), Some("1080p"));
        assert_eq!(s.description.as_deref(), Some("old text"));
        assert_eq!(s.filename.as_deref(), Some("f.mkv"));
        assert_eq!(
            (s.video_size, s.video_hash.as_deref()),
            (Some(5), Some("h"))
        );
        assert_eq!(s.binge_group.as_deref(), Some("g"));
        assert_eq!(s.subtitles.len(), 1);
        assert_eq!(s.subtitles[0].label.as_deref(), Some("CC"));
        assert!(matches!(s.source, StreamSource::Direct { headers, .. }
            if headers == [("User-Agent".to_owned(), "x".to_owned())]));
        let s = one(json!({"url": "https://a.example/v", "title": "old", "description": "new"}));
        assert_eq!(s.description.as_deref(), Some("new"));
    }

    #[test]
    fn skips_bad_streams_and_tolerates_missing_lists() {
        let value = json!({"streams": [
            {"url": 5}, {"infoHash": "short"}, {}, null, {"url": "https://a.example/v.mkv"}
        ]});
        assert_eq!(parse_streams(&value).unwrap().len(), 1);
        assert!(parse_streams(&json!({"streams": null})).unwrap().is_empty());
        assert!(parse_streams(&json!({})).unwrap().is_empty());
        assert_eq!(
            parse_streams(&json!([])).unwrap_err(),
            TransportError::BadResponse
        );
        assert_eq!(
            parse_streams(&json!({"streams": "x"})).unwrap_err(),
            TransportError::BadResponse
        );
    }

    #[test]
    fn debug_output_hides_addresses() {
        let s = one(json!({"url": "https://a.example/SECRET/v.mkv?k=SECRET",
            "subtitles": [{"id": "1", "url": "https://a.example/SECRET", "lang": "eng"}],
            "behaviorHints": {"proxyHeaders": {"request": {"Authorization": "SECRET"}}}}));
        let text = format!("{s:?}");
        assert!(
            text.contains("a.example") && !text.contains("SECRET"),
            "{text}"
        );
    }

    #[test]
    fn reads_catalogs() {
        let metas = parse_catalog(&json!({"metas": [
            {"id": "tt1", "type": "movie", "name": "A", "poster": "https://p", "posterShape": "landscape",
             "genres": ["Drama"], "imdbRating": 7.5, "releaseInfo": 2010},
            {"id": "tt2", "type": "movie", "name": "B", "posterShape": "weird"},
            {"type": "movie", "name": "no id"}
        ]}))
        .unwrap();
        assert_eq!(metas.len(), 2);
        assert_eq!(metas[0].poster_shape, PosterShape::Landscape);
        assert_eq!(metas[0].imdb_rating.as_deref(), Some("7.5"));
        assert_eq!(metas[0].release_info.as_deref(), Some("2010"));
        assert_eq!(metas[1].poster_shape, PosterShape::Poster);
        assert!(parse_catalog(&json!({"metas": null})).unwrap().is_empty());
    }

    #[test]
    fn reads_meta_as_object_or_list() {
        let meta = json!({
            "id": "tt1", "type": "series", "name": "Show", "cast": ["X"], "director": ["Y"],
            "trailers": [{"source": "yt1yt1yt1_-", "type": "Trailer"}, {"source": "no/id"}],
            "links": [{"name": "X", "category": "actor", "url": "https://a.example"}],
            "videos": [
                {"id": "tt1:1:1", "title": "Pilot", "season": 1, "episode": 1, "released": "2020-01-01T00:00:00.000Z"},
                {"id": "tt1:1:2", "name": "Named", "streams": [{"url": "https://a.example/v.mkv"}]},
                {"title": "no id"}
            ]
        });
        for value in [json!({"meta": meta}), json!({"meta": [meta]})] {
            let m = parse_meta(&value).unwrap().unwrap();
            assert_eq!(m.preview.name, "Show");
            assert_eq!(
                (m.cast.as_slice(), m.directors.as_slice()),
                (&["X".to_owned()][..], &["Y".to_owned()][..])
            );
            assert_eq!(m.trailers, ["yt1yt1yt1_-"]);
            assert_eq!(m.links[0].category, "actor");
            assert_eq!(m.videos.len(), 2);
            assert_eq!(m.videos[0].episode, Some(1));
            assert!(m.videos[0].streams.is_none());
            assert_eq!(m.videos[1].title, "Named");
            assert_eq!(m.videos[1].streams.as_ref().unwrap().len(), 1);
        }
        assert!(parse_meta(&json!({"meta": null})).unwrap().is_none());
        assert_eq!(
            parse_meta(&json!("x")).unwrap_err(),
            TransportError::BadResponse
        );
    }

    #[test]
    fn reads_subtitles() {
        let subs = parse_subtitles(&json!({"subtitles": [
            {"id": 7, "url": "https://a.example/a.srt", "lang": "eng"},
            {"url": "https://a.example/b.srt", "lang": "nld"},
            {"id": "c", "url": "file:///c.srt", "lang": "eng"}
        ]}))
        .unwrap();
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].id, "7");
        assert!(!subs[1].id.is_empty());
    }
}
