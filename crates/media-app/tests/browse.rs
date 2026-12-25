//! Home, discovery, search and title details.

mod common;

use std::time::Duration;

use common::{Addon, Rig, manifest, rig};
use media_app::api::{AppEvent, CatalogRow, ErrorCode, LoadStatus, Meta, MetaPreview, Reply};
use serde_json::{Value, json};
use tokio::time::sleep;
use wiremock::ResponseTemplate;

fn titles(ids: &[&str]) -> Value {
    let metas: Vec<Value> = ids
        .iter()
        .map(|id| json!({"id": id, "type": "movie", "name": format!("Film {id}")}))
        .collect();
    json!({"metas": metas})
}

fn catalog(id: &str, extra: Value) -> Value {
    json!({"type": "movie", "id": id, "name": format!("List {id}"), "extra": extra})
}

fn search_only() -> Value {
    json!([{"name": "search", "isRequired": true}])
}

async fn addon(r: &Rig, name: &str, catalogs: Value) -> (Addon, String) {
    let addon = Addon::start(manifest(name, json!({"catalogs": catalogs}))).await;
    let id = r.install(&addon.address()).await.install_id;
    (addon, id)
}

async fn home(r: &Rig, request_id: &str) -> Vec<CatalogRow> {
    match r
        .ok(json!({"type": "getHome", "requestId": request_id}))
        .await
    {
        Reply::Home { rows } => rows,
        other => panic!("{other:?}"),
    }
}

async fn search(r: &Rig, request_id: &str, text: &str) -> Vec<CatalogRow> {
    let command = json!({"type": "search", "requestId": request_id, "text": text});
    match r.ok(command).await {
        Reply::Search { groups } => groups,
        other => panic!("{other:?}"),
    }
}

/// Waits for this row to be something other than loading.
async fn row(r: &Rig, wanted: &str, name: &str) -> CatalogRow {
    r.event(|event| match event {
        AppEvent::CatalogRowChanged { request_id, row }
        | AppEvent::SearchGroupChanged {
            request_id,
            group: row,
        } if request_id == wanted
            && row.catalog_name == name
            && row.status != LoadStatus::Loading =>
        {
            Some(row.clone())
        }
        _ => None,
    })
    .await
}

fn ids(items: &[MetaPreview]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

#[tokio::test]
async fn home_shows_rows_as_they_finish() {
    let r = rig();
    let lists = json!([catalog("slow", json!([])), catalog("none", json!([]))]);
    let (one, _) = addon(&r, "One", lists).await;
    let slow = ResponseTemplate::new(200).set_body_json(titles(&["a", "b"]));
    one.answer(
        "/catalog/movie/slow.json",
        slow.set_delay(Duration::from_millis(300)),
    )
    .await;
    one.reply("/catalog/movie/none.json", titles(&[])).await;
    let (two, _) = addon(&r, "Two", json!([catalog("fast", json!([]))])).await;
    two.reply("/catalog/movie/fast.json", titles(&["c"])).await;
    r.take_events();

    let rows = home(&r, "h1").await;
    let about: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.addon_name.as_str(),
                row.catalog_name.as_str(),
                row.status,
            )
        })
        .collect();
    assert_eq!(
        about,
        [
            ("One", "List slow", LoadStatus::Loading),
            ("One", "List none", LoadStatus::Loading),
            ("Two", "List fast", LoadStatus::Loading),
        ]
    );
    let fast = row(&r, "h1", "List fast").await;
    assert_eq!(
        (fast.status, ids(&fast.items)),
        (LoadStatus::Ready, vec!["c"])
    );
    assert_eq!(fast.row_id, rows[2].row_id);
    assert_eq!(row(&r, "h1", "List none").await.status, LoadStatus::Empty);
    let so_far = || {
        let mut events = r.events();
        events.retain(|event| matches!(event, AppEvent::CatalogRowChanged { .. }));
        events.len()
    };
    assert_eq!(so_far(), 2);
    assert_eq!(ids(&row(&r, "h1", "List slow").await.items), ["a", "b"]);
    assert_eq!(so_far(), 3);

    // What is already known is there at once.
    let rows = home(&r, "h2").await;
    assert!(rows.iter().all(|row| row.status != LoadStatus::Loading));
}

#[tokio::test]
async fn one_broken_row_leaves_the_rest() {
    let r = rig();
    let lists = json!([catalog("bad", json!([])), catalog("good", json!([]))]);
    let (one, _) = addon(&r, "One", lists).await;
    one.answer("/catalog/movie/bad.json", ResponseTemplate::new(500))
        .await;
    one.reply("/catalog/movie/good.json", titles(&["a"])).await;
    home(&r, "h").await;
    let bad = row(&r, "h", "List bad").await;
    assert_eq!(bad.status, LoadStatus::Error);
    assert_eq!(bad.message.unwrap(), "The addon replied with error 500.");
    assert_eq!(row(&r, "h", "List good").await.status, LoadStatus::Ready);

    one.reply("/catalog/movie/bad.json", titles(&["b"])).await;
    r.take_events();
    let retry = |id: &str| json!({"type": "retryRow", "requestId": id, "rowId": bad.row_id});
    r.ok(retry("h")).await;
    assert_eq!(ids(&row(&r, "h", "List bad").await.items), ["b"]);
    let asked = one.asked().await;
    assert_eq!(asked.iter().filter(|at| at.contains("good")).count(), 1);
    assert_eq!(r.error(retry("other")).await.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn catalogs_with_other_required_extras_are_left_out() {
    let r = rig();
    let genre = json!([{"name": "genre", "isRequired": true, "options": ["Drama", "War"]},
        {"name": "skip"}]);
    let odd = json!([{"name": "mood", "isRequired": true}]);
    let empty_genre = json!([{"name": "genre", "isRequired": true}]);
    let lists = json!([
        catalog("plain", json!([{"name": "genre", "options": ["X"]}])),
        catalog("genre", genre),
        catalog("odd", odd),
        catalog("empty", empty_genre),
        catalog("search", search_only()),
    ]);
    let (one, id) = addon(&r, "One", lists).await;
    let rows = home(&r, "h").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].catalog_id, "plain");
    let offered = r.snapshot().await.catalogs;
    let about: Vec<_> = offered
        .iter()
        .map(|c| (c.id.as_str(), c.needs_genre, c.can_skip, c.genres.len()))
        .collect();
    assert_eq!(
        about,
        [("plain", false, false, 1), ("genre", true, true, 2)]
    );

    // The first genre stands in when none was chosen.
    one.reply("/catalog/movie/genre/genre=Drama.json", titles(&["d"]))
        .await;
    let command = json!({"type": "getCatalog", "installId": id, "kind": "movie",
        "id": "genre", "genre": null, "skip": 0});
    let Reply::Catalog { items, .. } = r.ok(command).await else {
        panic!()
    };
    assert_eq!(ids(&items), ["d"]);

    // Disabled addons offer nothing, and the interface hears about it.
    let patch = json!({"enabled": false});
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": patch}))
        .await;
    assert!(home(&r, "h2").await.is_empty());
    let last = r.events().into_iter().rev().find_map(|e| match e {
        AppEvent::AddonsChanged { catalogs, .. } => Some(catalogs),
        _ => None,
    });
    assert_eq!(last, Some(vec![]));
}

#[tokio::test]
async fn at_most_eight_requests_run_at_once() {
    let r = rig();
    let lists: Vec<Value> = (0..12)
        .map(|n| catalog(&format!("c{n}"), json!([])))
        .collect();
    let (one, _) = addon(&r, "One", json!(lists)).await;
    for n in 0..12 {
        let slow = ResponseTemplate::new(200)
            .set_body_json(titles(&["a"]))
            .set_delay(Duration::from_millis(600));
        one.answer(&format!("/catalog/movie/c{n}.json"), slow).await;
    }
    let count = async || {
        one.asked()
            .await
            .iter()
            .filter(|at| at.contains("catalog"))
            .count()
    };
    home(&r, "h").await;
    sleep(Duration::from_millis(300)).await;
    assert_eq!(count().await, 8);
    sleep(Duration::from_millis(600)).await;
    assert_eq!(count().await, 12);
}

#[tokio::test]
async fn a_hanging_addon_does_not_hold_up_others() {
    let r = rig();
    let lists: Vec<Value> = (0..16)
        .map(|n| catalog(&format!("c{n}"), json!([])))
        .collect();
    let (stuck, _) = addon(&r, "Stuck", json!(lists)).await;
    for n in 0..16 {
        let never = ResponseTemplate::new(200).set_delay(Duration::from_secs(60));
        stuck
            .answer(&format!("/catalog/movie/c{n}.json"), never)
            .await;
    }
    let (well, well_id) = addon(&r, "Well", json!([catalog("w", json!([]))])).await;
    well.reply("/catalog/movie/w.json", titles(&["a"])).await;
    let film = json!({"meta": {"id": "a", "type": "movie", "name": "Film"}});
    well.reply("/meta/movie/a.json", film).await;
    home(&r, "h").await;
    sleep(Duration::from_millis(100)).await;
    let healthy = async {
        assert_eq!(row(&r, "h", "List w").await.status, LoadStatus::Ready);
        assert_eq!(meta(&r, "a").await.preview.name, "Film");
        r.ok(
            json!({"type": "getCatalog", "installId": well_id, "kind": "movie",
            "id": "w", "genre": null, "skip": 0}),
        )
        .await;
    };
    let limit = Duration::from_secs(2);
    assert!(tokio::time::timeout(limit, healthy).await.is_ok());
}

#[tokio::test]
async fn a_row_of_a_removed_addon_cannot_be_retried() {
    let r = rig();
    let (one, id) = addon(&r, "One", json!([catalog("c", json!([]))])).await;
    one.answer("/catalog/movie/c.json", ResponseTemplate::new(500))
        .await;
    let row_id = home(&r, "h").await[0].row_id.clone();
    row(&r, "h", "List c").await;
    r.ok(json!({"type": "removeAddon", "installId": id})).await;
    let asked = one.asked().await.len();
    let retry = json!({"type": "retryRow", "requestId": "h", "rowId": row_id});
    assert_eq!(r.error(retry).await.code, ErrorCode::NotFound);
    assert_eq!(one.asked().await.len(), asked);
}

#[tokio::test]
async fn new_search_cancels_the_old() {
    let r = rig();
    let (one, _) = addon(&r, "One", json!([catalog("s", search_only())])).await;
    let slow = ResponseTemplate::new(200)
        .set_body_json(titles(&["old"]))
        .set_delay(Duration::from_millis(200));
    one.answer("/catalog/movie/s/search=ol.json", slow).await;
    one.reply("/catalog/movie/s/search=old.json", titles(&["new"]))
        .await;
    r.take_events();
    search(&r, "s1", " ol ").await;
    sleep(Duration::from_millis(50)).await;
    search(&r, "s2", "old").await;
    assert_eq!(ids(&row(&r, "s2", "List s").await.items), ["new"]);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(r.events().len(), 1, "{:?}", r.events());
    // Clearing the box also stops it.
    assert!(search(&r, "s3", "  ").await.is_empty());
}

#[tokio::test]
async fn search_asks_only_searchable_catalogs() {
    let r = rig();
    let lists = json!([
        catalog("plain", json!([])),
        catalog("both", json!([{"name": "search"}, {"name": "genre"}])),
        catalog(
            "strict",
            json!([{"name": "search"}, {"name": "x", "isRequired": true}])
        ),
    ]);
    addon(&r, "One", lists).await;
    let groups = search(&r, "s", "film").await;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].catalog_id, "both");
}

#[tokio::test]
async fn search_text_is_encoded() {
    let r = rig();
    let (one, _) = addon(&r, "One", json!([catalog("s", search_only())])).await;
    let at = "/catalog/movie/s/search=a%2Fb%20%26%20%C3%BC.json";
    one.reply(at, titles(&["x"])).await;
    search(&r, "s", "a/b & ü").await;
    assert_eq!(row(&r, "s", "List s").await.status, LoadStatus::Ready);
}

#[tokio::test]
async fn genre_and_skip_page_through() {
    let r = rig();
    let extra = json!([{"name": "genre", "options": ["War"]}, {"name": "skip"}]);
    let (one, id) = addon(&r, "One", json!([catalog("top", extra)])).await;
    one.reply(
        "/catalog/movie/top/genre=War.json",
        titles(&["a", "b", "b"]),
    )
    .await;
    one.reply(
        "/catalog/movie/top/genre=War&skip=3.json",
        titles(&["b", "c"]),
    )
    .await;
    one.reply(
        "/catalog/movie/top/genre=War&skip=5.json",
        titles(&["b", "c"]),
    )
    .await;
    let page = async |skip: u32| {
        let command = json!({"type": "getCatalog", "installId": id, "kind": "movie",
            "id": "top", "genre": "War", "skip": skip});
        match r.ok(command).await {
            Reply::Catalog {
                items,
                has_more,
                next_skip,
            } => (
                items.into_iter().map(|i| i.id).collect::<Vec<_>>(),
                has_more,
                next_skip,
            ),
            other => panic!("{other:?}"),
        }
    };
    let owned = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    assert_eq!(page(0).await, (owned(&["a", "b"]), true, 3));
    assert_eq!(page(3).await, (owned(&["c"]), true, 5));
    assert_eq!(
        page(3).await,
        (owned(&["c"]), true, 5),
        "asking again is harmless"
    );
    assert_eq!(page(5).await, (owned(&[]), false, 7));
    let missing = json!({"type": "getCatalog", "installId": id, "kind": "movie",
        "id": "nope", "genre": null, "skip": 0});
    assert_eq!(r.error(missing).await.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn repeated_titles_appear_once_per_row() {
    let r = rig();
    let (one, _) = addon(&r, "One", json!([catalog("top", json!([]))])).await;
    let mut list = titles(&["a", "a", "b"]);
    list["metas"][2]["name"] = json!("B\u{202e}\u{1b}");
    list["metas"][2]["poster"] = json!("javascript:alert(1)");
    one.reply("/catalog/movie/top.json", list).await;
    home(&r, "h").await;
    let row = row(&r, "h", "List top").await;
    assert_eq!(ids(&row.items), ["a", "b"]);
    assert_eq!(
        (row.items[1].name.as_str(), &row.items[1].poster),
        ("B", &None)
    );
}

async fn meta(r: &Rig, id: &str) -> Meta {
    match r
        .ok(json!({"type": "getMeta", "kind": "movie", "id": id}))
        .await
    {
        Reply::Meta { meta } => *meta,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn meta_falls_back_to_the_next_addon() {
    let r = rig();
    let (one, _) = addon(&r, "One", json!([])).await;
    let (two, _) = addon(&r, "Two", json!([])).await;
    let (three, id) = addon(&r, "Three", json!([])).await;
    one.answer("/meta/movie/t.json", ResponseTemplate::new(500))
        .await;
    two.reply("/meta/movie/t.json", json!({"meta": null})).await;
    let details = json!({"meta": {"id": "t", "type": "movie", "name": "Film", "runtime": "2h",
        "videos": [{"id": "v", "title": "Part", "streams": [{"url": "https://a.example/SECRET"}]}],
        "links": [{"name": "Someone", "category": "actor",
            "url": "stremio:///discover/https%3A%2F%2Fa.example%2FSECRET%2Fmanifest.json/movie/top"}]}});
    three.reply("/meta/movie/t.json", details).await;
    let found = meta(&r, "t").await;
    assert_eq!(
        (found.preview.name.as_str(), found.source_addon_id),
        ("Film", id)
    );
    assert_eq!(found.videos[0].title, "Part");
    assert_eq!(found.links[0].name, "Someone");
}

#[tokio::test]
async fn meta_unknown_everywhere_is_not_found() {
    let r = rig();
    let get = json!({"type": "getMeta", "kind": "movie", "id": "t"});
    let error = r.error(get.clone()).await;
    assert_eq!((error.code, error.retryable), (ErrorCode::NotFound, false));
    let (one, _) = addon(&r, "One", json!([])).await;
    one.reply("/meta/movie/t.json", json!({"meta": null})).await;
    let error = r.error(get.clone()).await;
    assert_eq!((error.code, error.retryable), (ErrorCode::NotFound, false));
    let (two, _) = addon(&r, "Two", json!([])).await;
    two.answer("/meta/movie/t.json", ResponseTemplate::new(500))
        .await;
    let error = r.error(get).await;
    assert_eq!((error.code, error.retryable), (ErrorCode::NotFound, true));
}

#[tokio::test]
async fn default_video_id_is_kept() {
    let r = rig();
    let (one, _) = addon(&r, "One", json!([])).await;
    let details = json!({"meta": {"id": "t", "type": "movie", "name": "Film",
        "behaviorHints": {"defaultVideoId": "tt7"}}});
    one.reply("/meta/movie/t.json", details).await;
    assert_eq!(meta(&r, "t").await.default_video_id.as_deref(), Some("tt7"));
}

async fn pass(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

#[tokio::test]
async fn results_are_reused_for_five_minutes() {
    let r = rig();
    let lists = json!([
        catalog("plain", json!([])),
        catalog("hour", json!([])),
        catalog("never", json!([])),
    ]);
    let (one, id) = addon(&r, "One", lists).await;
    let answer = |cache: &'static str| {
        ResponseTemplate::new(200)
            .set_body_json(titles(&["a"]))
            .insert_header("cache-control", cache)
    };
    one.reply("/catalog/movie/plain.json", titles(&["a"])).await;
    one.answer("/catalog/movie/hour.json", answer("max-age=3600"))
        .await;
    one.answer("/catalog/movie/never.json", answer("no-store"))
        .await;
    let ask = async || {
        for list in ["plain", "hour", "never"] {
            r.ok(
                json!({"type": "getCatalog", "installId": id, "kind": "movie",
                "id": list, "genre": null, "skip": 0}),
            )
            .await;
        }
        let asked = one.asked().await;
        ["plain", "hour", "never"].map(|l| asked.iter().filter(|at| at.contains(l)).count())
    };
    assert_eq!(ask().await, [1, 1, 1]);
    pass(Duration::from_secs(290)).await;
    assert_eq!(ask().await, [1, 1, 2]);
    pass(Duration::from_secs(20)).await;
    assert_eq!(ask().await, [2, 1, 3]);
}

#[tokio::test]
async fn types_that_cannot_be_shown_are_left_out() {
    let r = rig();
    let mut odd = catalog("odd", json!([]));
    odd["type"] = json!("mo\u{202e}vie");
    let genres = json!([{"name": "genre", "options": ["War", "\u{1b}[2J"]}]);
    let (one, _) = addon(&r, "One", json!([odd, catalog("top", genres)])).await;
    let offered = r.snapshot().await.catalogs;
    assert_eq!(
        (offered.len(), offered[0].genres.as_slice()),
        (1, &["War".to_owned()][..])
    );
    let mut list = titles(&["a", "b"]);
    list["metas"][1]["type"] = json!("\u{202e}x");
    one.reply("/catalog/movie/top.json", list).await;
    assert_eq!(home(&r, "h").await.len(), 1);
    assert_eq!(ids(&row(&r, "h", "List top").await.items), ["a"]);
}
