//! Hands files to the player over HTTP, on this PC only.

use std::{
    collections::HashMap,
    convert::Infallible,
    io,
    net::{Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

use hyper::{
    Method, Request, Response, StatusCode,
    body::{Body, Bytes, Frame, Incoming},
    header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HeaderValue, RANGE},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{net::TcpListener, sync::mpsc};
use tokio_util::sync::{CancellationToken, DropGuard};
use url::Url;

use crate::{
    lock,
    torrent::{Reader, Torrent},
};

const PIECE: usize = 64 * 1024;

/// By their random part of the address.
type Files = Arc<Mutex<HashMap<String, Shared>>>;

/// Dropping it ends every connection.
pub struct Server {
    address: SocketAddr,
    files: Files,
    _running: DropGuard,
}

#[derive(Clone)]
struct Shared {
    torrent: Arc<Torrent>,
    file: usize,
    len: u64,
    closed: CancellationToken,
}

/// A file that can be fetched. Dropping it ends its address and whatever is being sent.
pub struct Route {
    url: Url,
    token: String,
    files: Files,
}

impl Route {
    pub fn url(&self) -> Url {
        self.url.clone()
    }
}

impl Drop for Route {
    fn drop(&mut self) {
        if let Some(shared) = lock(&self.files).remove(&self.token) {
            shared.closed.cancel();
        }
    }
}

impl Server {
    pub async fn start() -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let files = Files::default();
        let running = CancellationToken::new();
        tokio::spawn(accept(listener, files.clone(), running.clone()));
        Ok(Server {
            address,
            files,
            _running: running.drop_guard(),
        })
    }

    pub fn add(&self, torrent: &Arc<Torrent>, file: usize, len: u64) -> io::Result<Route> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let token = format!("{:032x}", u128::from_ne_bytes(random));
        let url = Url::parse(&format!("http://{}/{token}", self.address));
        let shared = Shared {
            torrent: torrent.clone(),
            file,
            len,
            closed: CancellationToken::new(),
        };
        lock(&self.files).insert(token.clone(), shared);
        Ok(Route {
            url: url.map_err(io::Error::other)?,
            token,
            files: self.files.clone(),
        })
    }
}

async fn accept(listener: TcpListener, files: Files, running: CancellationToken) {
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = running.cancelled() => return,
        };
        let Ok((stream, _)) = accepted else {
            // Too many open files, for example. That passes.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            continue;
        };
        let (files, running) = (files.clone(), running.clone());
        tokio::spawn(async move {
            let service = service_fn(|request| {
                let answer = answer(&request, &files);
                async move { Ok::<_, Infallible>(answer) }
            });
            let connection = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
            tokio::select! {
                _ = connection => {}
                () = running.cancelled() => {}
            }
        });
    }
}

fn answer(request: &Request<Incoming>, files: &Files) -> Response<Sent> {
    let token = request.uri().path().trim_start_matches('/');
    let Some(shared) = lock(files).get(token).cloned() else {
        return empty(StatusCode::NOT_FOUND);
    };
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return empty(StatusCode::METHOD_NOT_ALLOWED);
    }
    let len = shared.len;
    let range = request.headers().get(RANGE).and_then(|r| r.to_str().ok());
    let (from, to, partial) = match range.map_or(Range::All, |range| parse(range, len)) {
        Range::All => (0, len, false),
        Range::Part(from, to) => (from, to, true),
        Range::Outside => {
            let mut refused = empty(StatusCode::RANGE_NOT_SATISFIABLE);
            set(&mut refused, CONTENT_RANGE, &format!("bytes */{len}"));
            return refused;
        }
    };
    let mut response = empty(StatusCode::OK);
    if partial {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        let range = format!("bytes {from}-{}/{len}", to - 1);
        set(&mut response, CONTENT_RANGE, &range);
    }
    set(&mut response, ACCEPT_RANGES, "bytes");
    set(&mut response, CONTENT_TYPE, "application/octet-stream");
    set(&mut response, CONTENT_LENGTH, &(to - from).to_string());
    if request.method() == Method::GET {
        let (pieces, sent) = mpsc::channel(2);
        tokio::spawn(send(shared, from, to, pieces));
        *response.body_mut() = Sent(Some(sent));
    }
    response
}

fn empty(status: StatusCode) -> Response<Sent> {
    let mut response = Response::new(Sent(None));
    *response.status_mut() = status;
    response
}

fn set(response: &mut Response<Sent>, name: hyper::header::HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Range {
    All,
    /// The end is not included.
    Part(u64, u64),
    Outside,
}

/// What is not understood, such as several ranges, asks for everything.
fn parse(range: &str, len: u64) -> Range {
    let parts = range.strip_prefix("bytes=").and_then(|r| r.split_once('-'));
    let Some((first, last)) = parts else {
        return Range::All;
    };
    let (from, to) = match (first.parse::<u64>(), last.parse::<u64>()) {
        (Ok(from), Ok(last)) if last < from => return Range::All,
        (Ok(from), Ok(last)) => (from, last.saturating_add(1).min(len)),
        (Ok(from), _) if last.is_empty() => (from, len),
        (_, Ok(count)) if first.is_empty() => (len.saturating_sub(count), len),
        _ => return Range::All,
    };
    if from < to {
        Range::Part(from, to)
    } else {
        Range::Outside
    }
}

/// Reads ahead by two pieces at most, and stops as soon as nobody takes them.
async fn send(shared: Shared, from: u64, to: u64, pieces: mpsc::Sender<io::Result<Bytes>>) {
    let mut reader = Reader::new(&shared.torrent, shared.file, from);
    let mut left = to - from;
    let mut buf = vec![0; PIECE];
    let sending = async {
        while left > 0 {
            let most = usize::try_from(left).map_or(PIECE, |left| left.min(PIECE));
            let piece = match reader.read(&mut buf[..most]).await {
                Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => Ok(Bytes::copy_from_slice(&buf[..n])),
                Err(e) => Err(e),
            };
            left -= piece.as_ref().map_or(0, |piece| piece.len() as u64);
            let ended = piece.is_err();
            if pieces.send(piece).await.is_err() || ended {
                return;
            }
        }
    };
    tokio::select! {
        () = sending => {}
        // The player left.
        () = pieces.closed() => {}
        () = shared.closed.cancelled() => {
            let _ = pieces.try_send(Err(io::ErrorKind::ConnectionAborted.into()));
        }
    }
}

/// The body of an answer.
struct Sent(Option<mpsc::Receiver<io::Result<Bytes>>>);

impl Body for Sent {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        match &mut self.0 {
            Some(pieces) => pieces.poll_recv(cx).map(|p| p.map(|p| p.map(Frame::data))),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }
}
