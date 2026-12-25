//! Pages that open in the user's browser.

use media_core::{input::parse_input, model::youtube_id};
use url::Url;

use crate::{
    App, LinkError,
    api::{AppError, AppEvent, ErrorCode, LinkTarget, Reply},
    lock,
};

const STREMIO: &str = "stremio://";
const LONGEST_LINK: usize = 8000;

/// Other addresses could open files or start programs.
pub fn web(address: &str) -> Option<Url> {
    let url = Url::parse(address.trim()).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// What may be said about an address: never more than its host.
pub fn site(url: &Url) -> Option<String> {
    url.host_str().map(str::to_owned)
}

impl From<LinkError> for AppError {
    fn from(error: LinkError) -> AppError {
        AppError::new(ErrorCode::Internal, error.to_string())
    }
}

impl App {
    /// Takes what the browser handed over, which can be anything. Only links to addons are
    /// passed on; nothing is asked or installed before the user says so.
    pub fn receive_link(&self, text: &str) {
        let is_addon = text.len() <= LONGEST_LINK
            && text.starts_with(STREMIO)
            // These open a page of a title, and would be mistaken for a host.
            && !text[STREMIO.len()..].starts_with('/')
            && parse_input(text).is_ok();
        if !is_addon || !lock(&self.settings).open_stremio_links {
            return;
        }
        let text = text.to_owned();
        *lock(&self.received_link) = Some(text.clone());
        (self.emit)(AppEvent::LinkReceived { text });
    }

    pub(crate) async fn open_link(&self, target: LinkTarget) -> Result<Reply, AppError> {
        let gone = || AppError::new(ErrorCode::NotFound, "That link is no longer there.");
        let url = match target {
            LinkTarget::Stream {
                session_id,
                stream_id,
            } => self.sessions.web_link(&session_id, &stream_id),
            LinkTarget::Details {
                meta_kind,
                meta_id,
                index,
            } => {
                let found = self.browser.details(&meta_kind, &meta_id).await;
                found.and_then(|details| web(&details.meta.links.get(index)?.url))
            }
            LinkTarget::Youtube { id } => {
                let id = youtube_id(&id).ok_or_else(|| {
                    AppError::new(ErrorCode::InvalidValue, "That is not a YouTube video.")
                })?;
                web(&format!("https://www.youtube.com/watch?v={id}"))
            }
            LinkTarget::SourceCode => web(env!("CARGO_PKG_REPOSITORY")),
            LinkTarget::ReleasePage => self.updater.release_page().and_then(|page| web(&page)),
        };
        (self.open_in_browser)(&url.ok_or_else(gone)?);
        Ok(Reply::Done)
    }
}
