use std::process::{Command, Output};

use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

async fn server(replies: &[(&str, Value)]) -> MockServer {
    let server = MockServer::start().await;
    for (at, body) in replies {
        Mock::given(path(format!("/SECRET{at}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    server
}

fn manifest(name: &str) -> Value {
    json!({
        "id": "org.test", "name": name, "version": "1.2.3", "types": ["movie"],
        "resources": ["stream", "catalog"], "behaviorHints": {"p2p": true},
        "catalogs": [{"type": "movie", "id": "top", "name": "Top"}]
    })
}

async fn run(args: Vec<String>, env: Vec<(&'static str, String)>) -> (Output, String) {
    let output = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_addon-cli"))
            .args(args)
            .env_remove("ADDON_PRIMARY")
            .env_remove("ADDON_BACKUP")
            .envs(env)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!text.contains("SECRET"), "{text}");
    (output, text)
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| (*a).to_owned()).collect()
}

fn address(server: &MockServer) -> String {
    format!("{}/SECRET/manifest.json", server.uri())
}

#[tokio::test]
async fn inspect_describes_addon() {
    let server = server(&[("/manifest.json", manifest("Test addon"))]).await;
    let (output, text) = run(args(&["inspect", &address(&server)]), vec![]).await;
    assert!(output.status.success(), "{text}");
    for part in [
        "Test addon",
        "1.2.3",
        "stream",
        "catalog",
        "Top",
        "torrents",
        "not encrypted",
    ] {
        assert!(text.contains(part), "missing {part}: {text}");
    }
}

#[tokio::test]
async fn catalog_lists_titles() {
    let found = json!({"metas": [{"id": "tt7", "type": "movie", "name": "Found film", "releaseInfo": "2001"}]});
    let server = server(&[
        ("/manifest.json", manifest("A")),
        ("/catalog/movie/top/search=big%20film.json", found),
    ])
    .await;
    let list = args(&[
        "catalog",
        &address(&server),
        "movie",
        "top",
        "--search",
        "big film",
    ]);
    let (output, text) = run(list, vec![]).await;
    assert!(output.status.success(), "{text}");
    assert!(text.contains("tt7") && text.contains("Found film") && text.contains("2001"));
}

#[tokio::test]
async fn streams_ranks_across_addons() {
    let one = json!({"streams": [
        {"name": "720p", "url": "https://cdn.example/SECRET/a.mkv"},
        {"name": "1080p\nline two", "url": "https://cdn.example/SECRET/b.mkv?k=SECRET"}
    ]});
    let first = server(&[
        ("/manifest.json", manifest("First")),
        ("/stream/movie/tt1.json", one),
    ])
    .await;
    let second = server(&[("/manifest.json", manifest("Second"))]).await;
    let list = args(&[
        "streams",
        "movie",
        "tt1",
        "--primary",
        &address(&first),
        "--quality",
        "1080",
    ]);
    let (output, text) = run(list, vec![("ADDON_BACKUP", address(&second))]).await;
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("First") && text.contains("Second") && text.contains("error 404"),
        "{text}"
    );
    let place = |part: &str| {
        text.find(part)
            .unwrap_or_else(|| panic!("missing {part}: {text}"))
    };
    assert!(place("1. 1080p") < place("2. 720p"), "{text}");
}

#[tokio::test]
async fn unreachable_addon_does_not_stop_the_others() {
    let good = server(&[
        ("/manifest.json", manifest("Good")),
        (
            "/stream/movie/tt1.json",
            json!({"streams": [{"name": "720p", "url": "https://c.example/v"}]}),
        ),
    ])
    .await;
    let down = "http://127.0.0.1:1/SECRET/manifest.json";
    let list = args(&[
        "streams",
        "movie",
        "tt1",
        "--primary",
        down,
        &address(&good),
    ]);
    let (output, text) = run(list, vec![]).await;
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("could not be reached") && text.contains("1. 720p"),
        "{text}"
    );
}

#[tokio::test]
async fn bad_address_is_one_plain_sentence() {
    let (output, text) = run(args(&["inspect", "http://SECRET.example/x"]), vec![]).await;
    assert_eq!(output.status.code(), Some(2), "{text}");
    assert_eq!(text.trim().lines().count(), 1, "{text}");
}

#[tokio::test]
async fn streams_needs_an_addon() {
    let (output, text) = run(args(&["streams", "movie", "tt1"]), vec![]).await;
    assert_eq!(output.status.code(), Some(2));
    assert!(text.contains("--primary"), "{text}");
}
