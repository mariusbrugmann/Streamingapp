//! An addon on this computer with 30 films, as far away as a usual server.

use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

pub const FILMS: usize = 30;
const LATENCY: Duration = Duration::from_millis(100);
/// 50 Mbps.
const BYTES_PER_SECOND: u64 = 50_000_000 / 8;
const CHUNK: usize = 64 << 10;

/// Serves the clip until the program ends. Returns the addon's address.
pub fn serve(port: u16, clip: PathBuf) -> std::io::Result<String> {
    // So that a missing clip is noticed now.
    File::open(&clip)?;
    // Only for this computer.
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let origin = format!("http://{}", listener.local_addr()?);
    let site = Arc::new((origin.clone(), clip));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let site = site.clone();
            // Players break connections off all the time.
            thread::spawn(move || answer(stream, &site.0, &site.1).ok());
        }
    });
    Ok(format!("{origin}/manifest.json"))
}

fn answer(mut stream: TcpStream, origin: &str, clip: &Path) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).take(16 << 10).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let mut range = None;
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
    }
    thread::sleep(LATENCY);
    // Every film has its own address, so nothing is there from the one before.
    if path.starts_with("/clip/") {
        return send_clip(&mut stream, clip, range.as_deref(), method == "HEAD");
    }
    let (status, body) = match reply(path, origin) {
        Some(body) => ("200 OK", body.to_string()),
        None => ("404 Not Found", "{}".to_owned()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if method != "HEAD" {
        stream.write_all(body.as_bytes())?;
    }
    Ok(())
}

fn reply(path: &str, origin: &str) -> Option<Value> {
    let film = |n: usize| json!({"id": format!("start{n:02}"), "type": "movie", "name": format!("Start {n:02}")});
    let number = |path: &str| {
        let n = path.strip_suffix(".json")?.parse().ok()?;
        (1..=FILMS).contains(&n).then_some(n)
    };
    if let Some(n) = path.strip_prefix("/meta/movie/start").and_then(number) {
        return Some(json!({"meta": film(n)}));
    }
    if let Some(n) = path.strip_prefix("/stream/movie/start").and_then(number) {
        let url = format!("{origin}/clip/{n:02}.mp4");
        return Some(json!({"streams": [{"name": "Clip 1080p", "url": url}]}));
    }
    match path {
        "/manifest.json" => Some(json!({
            "id": "start.compare", "version": "1.0.0", "name": "Start times",
            "description": "One plain colour, 30 times. Only for measuring.",
            "types": ["movie"], "resources": ["catalog", "meta", "stream"],
            "idPrefixes": ["start"],
            "catalogs": [{"type": "movie", "id": "starts", "name": "Start times"}],
        })),
        "/catalog/movie/starts.json" => {
            Some(json!({"metas": (1..=FILMS).map(film).collect::<Vec<_>>()}))
        }
        _ => None,
    }
}

/// The first and last byte asked for.
fn wanted(range: Option<&str>, size: u64) -> Option<(u64, u64)> {
    let Some(range) = range else {
        return Some((0, size - 1));
    };
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let last = size - 1;
    let (from, to) = match (from, to) {
        ("", count) => (size.saturating_sub(count.parse().ok()?), last),
        (from, "") => (from.parse().ok()?, last),
        (from, to) => (from.parse().ok()?, to.parse::<u64>().ok()?.min(last)),
    };
    (from <= to).then_some((from, to))
}

fn send_clip(
    stream: &mut TcpStream,
    clip: &Path,
    range: Option<&str>,
    only_head: bool,
) -> std::io::Result<()> {
    let mut file = File::open(clip)?;
    let size = file.metadata()?.len();
    let common = "Access-Control-Allow-Origin: *\r\nConnection: close";
    let Some((from, to)) = wanted(range, size) else {
        return write!(
            stream,
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{size}\r\n\
             Content-Length: 0\r\n{common}\r\n\r\n"
        );
    };
    let status = match range {
        Some(_) => format!("206 Partial Content\r\nContent-Range: bytes {from}-{to}/{size}"),
        None => "200 OK".to_owned(),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\n\
         Content-Length: {}\r\n{common}\r\n\r\n",
        to - from + 1
    )?;
    if only_head {
        return Ok(());
    }
    file.seek(SeekFrom::Start(from))?;
    let mut left = to - from + 1;
    let mut part = vec![0; CHUNK];
    let (started, mut sent) = (Instant::now(), 0);
    while left > 0 {
        let size = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
        file.read_exact(&mut part[..size])?;
        stream.write_all(&part[..size])?;
        left -= size as u64;
        sent += size as u64;
        let due = Duration::from_micros(sent * 1_000_000 / BYTES_PER_SECOND);
        thread::sleep(due.saturating_sub(started.elapsed()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(address: &str, path: &str, more: &str) -> (String, Vec<u8>, Duration) {
        let host = address.trim_start_matches("http://");
        let host = host.trim_end_matches("/manifest.json");
        let started = Instant::now();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\n{more}\r\n").unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8(all[..end].to_vec()).unwrap();
        (head, all[end..].to_vec(), started.elapsed())
    }

    fn site(size: usize) -> String {
        let name = format!("clip-{}-{size}", std::process::id());
        let clip = std::env::temp_dir().join(name);
        let bytes: Vec<u8> = (0..size).map(|n| u8::try_from(n % 251).unwrap()).collect();
        std::fs::write(&clip, bytes).unwrap();
        serve(0, clip).unwrap()
    }

    #[test]
    fn thirty_films_each_with_its_own_clip() {
        let address = site(1000);
        let json =
            |path: &str| -> Value { serde_json::from_slice(&get(&address, path, "").1).unwrap() };
        let films = json("/catalog/movie/starts.json");
        assert_eq!(films["metas"].as_array().unwrap().len(), FILMS);
        let first = json("/stream/movie/start01.json")["streams"][0]["url"].clone();
        let last = json("/stream/movie/start30.json")["streams"][0]["url"].clone();
        assert!(first.as_str().unwrap().ends_with("/clip/01.mp4"));
        assert_ne!(first, last);
        for missing in ["/stream/movie/start31.json", "/else"] {
            assert!(get(&address, missing, "").0.starts_with("HTTP/1.1 404"));
        }
    }

    #[test]
    fn sends_the_part_that_was_asked_for_and_as_slowly_as_the_internet() {
        let size = 2_000_000;
        let address = site(size);
        let (head, body, took) = get(&address, "/clip/01.mp4", "");
        assert!(head.starts_with("HTTP/1.1 200"));
        assert_eq!(body.len(), size);
        // A tenth of a second, and then 2 MB at 50 Mbps.
        assert!(took >= Duration::from_millis(100 + 300), "{took:?}");
        let (head, body, took) = get(&address, "/clip/01.mp4", "Range: bytes=5-9\r\n");
        assert!(head.contains("206") && head.contains("bytes 5-9/2000000"));
        assert_eq!(body, [5, 6, 7, 8, 9]);
        assert!(took >= LATENCY);
        let (_, body, _) = get(&address, "/clip/01.mp4", "range: bytes=1999990-\r\n");
        assert_eq!(body.len(), 10);
        let (head, ..) = get(&address, "/clip/01.mp4", "Range: bytes=2000000-\r\n");
        assert!(head.starts_with("HTTP/1.1 416"));
    }
}
