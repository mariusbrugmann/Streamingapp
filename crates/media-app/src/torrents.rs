//! The way torrents take, and what the interface learns about it.

use std::{
    net::Ipv6Addr,
    sync::{Arc, Mutex},
};

use media_core::{
    database::Database,
    player::{EngineState, Proxy, ProxyState, TorrentRoute, TorrentStatus},
    registry::SecretBox,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    Emit, TorrentControl,
    api::{
        AppError, AppEvent, ErrorCode, Reply, TorrentEngineState, TorrentProxyState, TorrentState,
    },
    lock,
};

/// Sealed, and written in hexadecimal digits. Empty without a proxy.
const NAME: &str = "torrent_proxy";

/// As it is sealed.
#[derive(Serialize, Deserialize)]
struct Saved {
    host: String,
    port: u16,
    login: Option<(String, String)>,
}

pub struct Network {
    torrents: Arc<dyn TorrentControl>,
    database: Database,
    secrets: Arc<dyn SecretBox>,
    route: Arc<Mutex<TorrentRoute>>,
}

impl Network {
    /// Sets the way before anything can open a torrent.
    pub fn new(
        torrents: Arc<dyn TorrentControl>,
        database: Database,
        secrets: Arc<dyn SecretBox>,
        emit: Emit,
    ) -> Result<Network, AppError> {
        let saved = database.setting(NAME)?.filter(|text| !text.is_empty());
        let route = saved.map_or(TorrentRoute::Direct, |text| {
            let proxy = unsealed(&text, &*secrets);
            proxy.map_or(TorrentRoute::Blocked, TorrentRoute::Proxy)
        });
        torrents.set_route(route.clone());
        let route = Arc::new(Mutex::new(route));
        let (mut status, known) = (torrents.status(), route.clone());
        tokio::spawn(async move {
            let mut told = None;
            while status.changed().await.is_ok() {
                // Not in one go: the way is set while its status changes.
                let now = *status.borrow_and_update();
                let state = state(&lock(&known), now);
                if told.as_ref() != Some(&state) {
                    emit(AppEvent::TorrentStateChanged {
                        state: state.clone(),
                    });
                    told = Some(state);
                }
            }
        });
        Ok(Network {
            torrents,
            database,
            secrets,
            route,
        })
    }

    pub fn state(&self) -> TorrentState {
        let status = *self.torrents.status().borrow();
        state(&lock(&self.route), status)
    }

    /// Saves it first, so that no later start goes past it.
    pub fn set(
        &self,
        host: &str,
        port: u16,
        user: Option<String>,
        password: Option<String>,
    ) -> Result<(), AppError> {
        let mut route = lock(&self.route);
        let known = match &*route {
            TorrentRoute::Proxy(Proxy { login, .. }) => login.as_ref(),
            _ => None,
        };
        let login = match user.filter(|user| !user.is_empty()) {
            None => None,
            Some(user) => {
                let password = password.or_else(|| known.map(|(_, password)| password.clone()));
                let password = password.filter(|password| !password.is_empty());
                let password = password.ok_or_else(|| invalid("Type the password too."))?;
                if user.len() > 255 || password.len() > 255 {
                    return Err(invalid("The name or the password is too long."));
                }
                Some((user, password))
            }
        };
        let host = check_host(host).ok_or_else(|| {
            invalid("Type the proxy's address without a port, such as proxy.example or 10.0.0.2.")
        })?;
        if port == 0 {
            return Err(invalid("The port must be from 1 to 65535."));
        }
        let proxy = Proxy { host, port, login };
        let sealed = sealed(&proxy, &*self.secrets)
            .ok_or_else(|| AppError::new(ErrorCode::Internal, "The proxy could not be saved."))?;
        self.database.set_setting(NAME, &sealed)?;
        *route = TorrentRoute::Proxy(proxy.clone());
        self.torrents.set_route(route.clone());
        let torrents = self.torrents.clone();
        tokio::spawn(async move { torrents.check_proxy(&proxy).await });
        Ok(())
    }

    pub fn remove(&self) -> Result<(), AppError> {
        let mut route = lock(&self.route);
        self.database.set_setting(NAME, "")?;
        *route = TorrentRoute::Direct;
        self.torrents.set_route(TorrentRoute::Direct);
        Ok(())
    }

    /// To be called once the database is empty.
    pub fn forget(&self) {
        let mut route = lock(&self.route);
        *route = TorrentRoute::Direct;
        self.torrents.set_route(TorrentRoute::Direct);
    }

    pub async fn test(&self) -> Result<Reply, AppError> {
        let route = lock(&self.route).clone();
        match route {
            TorrentRoute::Proxy(proxy) => {
                // The state says how it went.
                let _ = self.torrents.check_proxy(&proxy).await;
                Ok(Reply::Done)
            }
            _ => Err(AppError::new(ErrorCode::NotFound, "No proxy is set up.")),
        }
    }
}

fn invalid(message: &str) -> AppError {
    AppError::new(ErrorCode::InvalidValue, message)
}

/// A name or an address, and nothing else.
fn check_host(text: &str) -> Option<String> {
    let text = text.trim();
    let bare = text.trim_start_matches('[').trim_end_matches(']');
    if let Ok(address) = bare.parse::<Ipv6Addr>() {
        return Some(address.to_string());
    }
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    if text.is_empty() || !text.chars().all(plain) {
        return None;
    }
    let url = Url::parse(&format!("http://{text}")).ok()?;
    Some(url.host_str()?.to_owned())
}

fn sealed(proxy: &Proxy, secrets: &dyn SecretBox) -> Option<String> {
    let Proxy { host, port, login } = proxy.clone();
    let plain = serde_json::to_vec(&Saved { host, port, login }).ok()?;
    let sealed = secrets.seal(&plain).ok()?;
    Some(sealed.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn unsealed(text: &str, secrets: &dyn SecretBox) -> Option<Proxy> {
    let digits = text.as_bytes().chunks(2);
    let bytes: Option<Vec<u8>> = digits
        .map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok())
        .collect();
    let plain = secrets.open(&bytes?).ok()?;
    let Saved { host, port, login } = serde_json::from_slice(&plain).ok()?;
    Some(Proxy { host, port, login })
}

fn state(route: &TorrentRoute, status: TorrentStatus) -> TorrentState {
    let proxy = match route {
        TorrentRoute::Proxy(proxy) => Some(proxy),
        _ => None,
    };
    let login = proxy.and_then(|proxy| proxy.login.as_ref());
    TorrentState {
        engine: match status.engine {
            EngineState::Off => TorrentEngineState::Off,
            EngineState::Starting => TorrentEngineState::Starting,
            EngineState::Running => TorrentEngineState::Running,
        },
        proxy: match status.proxy {
            ProxyState::Off => TorrentProxyState::Off,
            ProxyState::Unknown => TorrentProxyState::NotTested,
            ProxyState::Checking => TorrentProxyState::Checking,
            ProxyState::Works => TorrentProxyState::Works,
            ProxyState::Fails => TorrentProxyState::Fails,
        },
        proxy_host: proxy.map(|proxy| proxy.host.clone()),
        proxy_port: proxy.map(|proxy| proxy.port),
        proxy_user: login.map(|(user, _)| user.clone()),
        has_password: login.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_a_name_or_an_address() {
        for (text, host) in [
            (" Proxy.Example ", "proxy.example"),
            ("10.0.0.2", "10.0.0.2"),
            ("[::1]", "::1"),
            ("my_pc", "my_pc"),
        ] {
            assert_eq!(check_host(text).as_deref(), Some(host), "{text}");
        }
        for wrong in [
            "",
            "a b",
            "socks5://a",
            "a:1080",
            "me@a",
            "a/b",
            "a?b",
            "999.1.1.1",
            "%41",
        ] {
            assert_eq!(check_host(wrong), None, "{wrong}");
        }
    }
}
