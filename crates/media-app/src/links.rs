//! Pages that open in the user's browser.

use media_core::model::youtube_id;
use url::Url;

use crate::{
    App,
    api::{AppError, ErrorCode, LinkTarget, Reply},
};

/// Other addresses could open files or start programs.
pub fn web(address: &str) -> Option<Url> {
    let url = Url::parse(address.trim()).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// What may be said about an address: never more than its host.
pub fn site(url: &Url) -> Option<String> {
    url.host_str().map(str::to_owned)
}

impl App {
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
        };
        (self.open_in_browser)(&url.ok_or_else(gone)?);
        Ok(Reply::Done)
    }
}
