//! Speaks to a SOCKS5 proxy (RFC 1928 and 1929), and tells what can go through one.

use std::{
    fmt::Write,
    io::{Error, ErrorKind},
    time::Duration,
};

use media_core::player::Proxy;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use url::Url;

const LIMIT: Duration = Duration::from_secs(10);

const VERSION: u8 = 5;
const NO_LOGIN: u8 = 0;
const LOGIN: u8 = 2;
const LOGIN_VERSION: u8 = 1;

/// A tracker that is asked by UDP would be asked past the proxy.
pub fn can_carry(tracker: &str) -> bool {
    Url::parse(tracker).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// With the `h`, the proxy looks up names too.
pub fn address(proxy: &Proxy) -> String {
    let host = match proxy.host.contains(':') {
        true => format!("[{}]", proxy.host),
        false => proxy.host.clone(),
    };
    let login = proxy
        .login
        .as_ref()
        .map_or(String::new(), |(name, password)| {
            format!("{}:{}@", encoded(name), encoded(password))
        });
    format!("socks5h://{login}{host}:{}", proxy.port)
}

fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut done, byte| {
        if byte.is_ascii_alphanumeric() {
            done.push(byte.into());
        } else {
            let _ = write!(done, "%{byte:02X}");
        }
        done
    })
}

/// Connects and signs in. Asks for nobody.
pub async fn check(proxy: &Proxy) -> std::io::Result<()> {
    let checked = timeout(LIMIT, sign_in(proxy)).await;
    checked.unwrap_or(Err(ErrorKind::TimedOut.into()))
}

async fn sign_in(proxy: &Proxy) -> std::io::Result<()> {
    let mut stream = TcpStream::connect((proxy.host.as_str(), proxy.port)).await?;
    let methods: &[u8] = match proxy.login {
        Some(_) => &[NO_LOGIN, LOGIN],
        None => &[NO_LOGIN],
    };
    let mut hello = vec![VERSION, methods.len() as u8];
    hello.extend(methods);
    stream.write_all(&hello).await?;
    let mut answer = [0; 2];
    stream.read_exact(&mut answer).await?;
    match (answer, &proxy.login) {
        ([VERSION, NO_LOGIN], _) => Ok(()),
        ([VERSION, LOGIN], Some((name, password))) => {
            let mut login = vec![LOGIN_VERSION];
            for text in [name, password] {
                let length = u8::try_from(text.len()).map_err(Error::other)?;
                login.push(length);
                login.extend(text.as_bytes());
            }
            stream.write_all(&login).await?;
            stream.read_exact(&mut answer).await?;
            match answer[1] {
                0 => Ok(()),
                _ => Err(ErrorKind::PermissionDenied.into()),
            }
        }
        _ => Err(ErrorKind::PermissionDenied.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_addresses_that_can_be_read_again() {
        let mut proxy = Proxy {
            host: "::1".into(),
            port: 1080,
            login: Some(("a@b".into(), "c:/ \u{e4}".into())),
        };
        assert_eq!(
            address(&proxy),
            "socks5h://a%40b:c%3A%2F%20%C3%A4@[::1]:1080"
        );
        proxy.host = "proxy.example".into();
        proxy.login = None;
        assert_eq!(address(&proxy), "socks5h://proxy.example:1080");
    }
}
