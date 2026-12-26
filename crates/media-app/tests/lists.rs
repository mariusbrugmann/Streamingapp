//! Reading the lists of addons, and searching them.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use common::{Addon, FakeBox, Rig, manifest, play, rig_in, rig_reading};
use media_app::{
    ReadingPace,
    api::{AppEvent, ErrorCode, ListResults, ListsState, LoadStatus, Meta, Reply},
};
use media_core::{
    database::Database,
    titles::{ListKey, TitleIndex},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::sleep;
use wiremock::{Mock, Request, Respond, ResponseTemplate, matchers::path_regex};

const QUICK: ReadingPace = ReadingPace {
    first: Duration::from_millis(10),
    between: Duration::from_millis(10),
};

fn quick() -> Rig {
    quick_in(Arc::new(TempDir::new().unwrap()))
}

fn quick_in(dir: Arc<TempDir>) -> Rig {
    rig_reading(dir, Arc::default(), QUICK)
}

/// Ten films on each page, or always the same ten.
struct Pages {
    skips: bool,
    pages: usize,
    delay: Duration,
    running: Arc<AtomicUsize>,
}

fn pages(pages: usize) -> Pages {
    Pages {
        skips: true,
        pages,
        delay: Duration::ZERO,
        running: Arc::default(),
    }
}

impl Respond for Pages {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.running.fetch_add(1, Ordering::SeqCst);
        let path = request.url.path().trim_end_matches(".json").to_owned();
        let list = path.split('/').nth(4).unwrap().to_owned();
        let skip = path
            .split_once("skip=")
            .map_or(0, |(_, n)| n.parse().unwrap());
        let from = if self.skips { skip } else { 0 };
        let metas: Vec<Value> = (from..(from + 10).min(self.pages * 10))
            .map(|n| film(&format!("{list}{n}"), &format!("Film {list} number{n}")))
            .collect();
        ResponseTemplate::new(200)
            .set_body_json(json!({"metas": metas}))
            .set_delay(self.delay)
    }
}

fn film(id: &str, name: &str) -> Value {
    json!({"id": id, "type": "movie", "name": name, "poster": "https://img.example/p.jpg"})
}

fn catalog(id: &str, extra: &[&str]) -> Value {
    let extra: Vec<Value> = extra.iter().map(|name| json!({"name": name})).collect();
    json!({"type": "movie", "id": id, "name": format!("List {id}"), "extra": extra})
}

fn search_only() -> Value {
    json!({"type": "movie", "id": "find", "name": "Find",
        "extra": [{"name": "search", "isRequired": true}]})
}

async fn addon(name: &str, catalogs: Value, answers: Pages) -> Addon {
    let addon = Addon::start(manifest(name, json!({"catalogs": catalogs}))).await;
    Mock::given(path_regex("^/SECRET/catalog/"))
        .respond_with(answers)
        .with_priority(255)
        .mount(&addon.0)
        .await;
    addon
}

async fn lists(r: &Rig, text: &str) -> ListResults {
    match r.ok(json!({"type": "searchLists", "text": text})).await {
        Reply::SearchLists { result } => result,
        other => panic!("{other:?}"),
    }
}

async fn found(r: &Rig, text: &str) -> Vec<String> {
    let items = lists(r, text).await.items;
    items.into_iter().map(|item| item.id).collect()
}

/// Once every list was read.
async fn ready(r: &Rig) {
    for _ in 0..500 {
        if lists(r, "").await.state == ListsState::Ready {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("still reading");
}

async fn finds(r: &Rig, text: &str, wanted: &[&str]) {
    let mut last = Vec::new();
    for _ in 0..300 {
        last = found(r, text).await;
        if last == wanted {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("{text}: {last:?} instead of {wanted:?}");
}

async fn asked_for_lists(addon: &Addon) -> Vec<String> {
    let mut asked = addon.asked().await;
    asked.retain(|path| path.starts_with("/catalog/"));
    asked
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(now.as_secs()).unwrap()
}

/// As if every list of the addon had been read that long ago.
fn read_ago(dir: &TempDir, install_id: &str, list: &str, seconds: i64) {
    let database = Database::open(&dir.path().join("app.db")).unwrap();
    let index = TitleIndex::new(database, Arc::new(FakeBox));
    let key = ListKey {
        install_id: install_id.into(),
        kind: "movie".into(),
        catalog_id: list.into(),
    };
    assert!(index.last_read(&key).unwrap().is_some());
    index.finish_reading(&key, now() - seconds).unwrap();
}

/// Waits for something that takes longer on a slow computer.
async fn until(is_so: impl AsyncFn() -> bool) {
    for _ in 0..500 {
        if is_so().await {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("It did not happen within 5 s.");
}

#[tokio::test]
async fn reads_ten_pages_and_no_more() {
    let one = addon("One", json!([catalog("top", &["skip"])]), pages(50)).await;
    let r = quick();
    r.install(&one.address()).await;
    assert_eq!(lists(&r, "").await.state, ListsState::Reading);
    ready(&r).await;
    let asked = asked_for_lists(&one).await;
    assert_eq!(asked.len(), 10, "{asked:?}");
    assert_eq!(asked[0], "/catalog/movie/top.json");
    assert_eq!(asked[1], "/catalog/movie/top/skip=10.json");
    assert_eq!(asked[9], "/catalog/movie/top/skip=90.json");
    assert_eq!(found(&r, "number99").await, ["top99"]);
}

#[tokio::test]
async fn stops_when_a_page_has_nothing_new() {
    let same = Pages {
        skips: false,
        ..pages(1)
    };
    let one = addon("One", json!([catalog("top", &["skip"])]), same).await;
    let r = quick();
    r.install(&one.address()).await;
    ready(&r).await;
    assert_eq!(asked_for_lists(&one).await.len(), 2);
    // An honest one ends with an empty page.
    let two = addon("Two", json!([catalog("new", &["skip"])]), pages(2)).await;
    r.install(&two.address()).await;
    ready(&r).await;
    assert_eq!(asked_for_lists(&two).await.len(), 3);
}

#[tokio::test]
async fn a_list_without_skip_is_read_once() {
    let needs_choice = json!({"type": "movie", "id": "genres", "name": "G",
        "extra": [{"name": "genre", "isRequired": true, "options": ["Drama"]}]});
    let all = json!([catalog("top", &[]), needs_choice, search_only()]);
    let one = addon("One", all, pages(5)).await;
    let r = quick();
    r.install(&one.address()).await;
    ready(&r).await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(asked_for_lists(&one).await, ["/catalog/movie/top.json"]);
}

#[tokio::test]
async fn one_page_at_a_time_and_never_while_a_video_starts_or_plays() {
    let slow = Pages {
        delay: Duration::from_millis(60),
        ..pages(50)
    };
    let running = slow.running.clone();
    let all = json!([catalog("top", &["skip"]), catalog("new", &["skip"])]);
    let one = addon("One", all, slow).await;
    let r = quick();
    play::library(&r).await;
    let opened = play::open(&r, "movie", "m", None).await;
    r.install(&one.address()).await;
    for _ in 0..200 {
        if running.load(Ordering::SeqCst) >= 2 {
            break;
        }
        sleep(Duration::from_millis(5)).await;
    }
    // Two at a time would have asked for both lists by now.
    assert!(
        asked_for_lists(&one)
            .await
            .iter()
            .all(|path| path.contains("top"))
    );
    r.ok(json!({"type": "playBest", "sessionId": opened.session_id}))
        .await;
    sleep(Duration::from_millis(50)).await;
    let before = asked_for_lists(&one).await.len();
    sleep(Duration::from_millis(400)).await;
    assert_eq!(asked_for_lists(&one).await.len(), before);
    r.ok(json!({"type": "stop"})).await;
    ready(&r).await;
    // The page that was given up is asked for again, so nothing is missing.
    assert_eq!(found(&r, "top number0").await, ["top0"]);
    assert_eq!(found(&r, "top number99").await, ["top99"]);
    assert_eq!(found(&r, "new number99").await, ["new99"]);
}

#[tokio::test]
async fn reads_again_after_a_day() {
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    let dir = Arc::new(TempDir::new().unwrap());
    let r = quick_in(dir.clone());
    let id = r.install(&one.address()).await.install_id;
    ready(&r).await;
    drop(r);
    read_ago(&dir, &id, "top", 23 * 3600);
    let r = quick_in(dir.clone());
    sleep(Duration::from_millis(200)).await;
    assert_eq!(asked_for_lists(&one).await.len(), 1);
    drop(r);
    // Also when the clock was wrong.
    for (count, ago) in [(2, 24 * 3600 + 5), (3, -3600)] {
        read_ago(&dir, &id, "top", ago);
        let r = quick_in(dir.clone());
        assert_eq!(lists(&r, "").await.state, ListsState::Ready);
        until(async || asked_for_lists(&one).await.len() == count).await;
    }
}

#[tokio::test]
async fn a_failing_list_waits_for_the_next_start_and_leaves_the_rest() {
    let all = json!([catalog("bad", &["skip"]), catalog("top", &["skip"])]);
    let one = addon("One", all, pages(1)).await;
    one.answer(
        "/catalog/movie/bad/skip=10.json",
        ResponseTemplate::new(500),
    )
    .await;
    let dir = Arc::new(TempDir::new().unwrap());
    let r = quick_in(dir.clone());
    r.install(&one.address()).await;
    ready(&r).await;
    // What came before the failure stays.
    finds(&r, "bad number3", &["bad3"]).await;
    finds(&r, "top number3", &["top3"]).await;
    let bad = |asked: Vec<String>| asked.iter().filter(|path| path.contains("bad")).count();
    // Another change to the addons is no reason to try again.
    let id = r.addons().await[0].install_id.clone();
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": {"timeoutMs": 4000}}))
        .await;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(bad(asked_for_lists(&one).await), 2);
    drop(r);
    let _r = quick_in(dir);
    until(async || bad(asked_for_lists(&one).await) == 4).await;
}

#[tokio::test]
async fn home_and_discover_fill_it_at_once() {
    let genre = json!({"type": "movie", "id": "genres", "name": "G",
        "extra": [{"name": "genre", "isRequired": true, "options": ["Drama"]}]});
    let one = addon("One", json!([catalog("top", &["skip"]), genre]), pages(3)).await;
    let r = rig_in(Arc::new(TempDir::new().unwrap()));
    let id = r.install(&one.address()).await.install_id;
    r.ok(json!({"type": "getHome", "requestId": "h"})).await;
    finds(&r, "top number3", &["top3"]).await;
    r.event(|event| matches!(event, AppEvent::ListsChanged).then_some(()))
        .await;
    assert_eq!(found(&r, "number13").await, [] as [&str; 0]);
    let page = |list: &str, skip: u32| {
        json!({"type": "getCatalog", "installId": id, "kind": "movie", "id": list,
            "genre": null, "skip": skip})
    };
    r.ok(page("top", 10)).await;
    finds(&r, "top number13", &["top13"]).await;
    r.ok(page("genres", 0)).await;
    finds(&r, "genres number3", &["genres3"]).await;
    assert_eq!(
        lists(&r, "").await.state,
        ListsState::Reading,
        "not read to the end"
    );
}

#[tokio::test]
async fn a_film_on_page_three_is_found_without_a_search_addon() {
    let one = addon("One", json!([catalog("top", &["skip"])]), pages(3)).await;
    let r = quick();
    r.install(&one.address()).await;
    ready(&r).await;
    r.take_events();
    let result = lists(&r, "FILM numb").await;
    assert_eq!(result.items.len(), 30);
    let result = lists(&r, " number25 ").await;
    assert_eq!(result.items[0].name, "Film top number25");
    assert_eq!(
        result.items[0].poster.as_deref(),
        Some("https://img.example/p.jpg")
    );
    assert_eq!(
        found(&r, "f").await,
        [] as [&str; 0],
        "one letter is too short"
    );
}

#[tokio::test]
async fn finds_after_a_restart_without_network() {
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    let dir = Arc::new(TempDir::new().unwrap());
    let r = quick_in(dir.clone());
    r.install(&one.address()).await;
    ready(&r).await;
    drop((r, one));
    let r = quick_in(dir);
    assert_eq!(found(&r, "number5").await, ["top5"]);
}

#[tokio::test]
async fn a_new_addon_is_read_right_away() {
    let r = quick();
    assert_eq!(lists(&r, "film").await.state, ListsState::Empty);
    sleep(Duration::from_millis(100)).await;
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    r.install(&one.address()).await;
    finds(&r, "number5", &["top5"]).await;
    // So is one that is turned on again after its list was never read.
    let two = addon("Two", json!([catalog("new", &[])]), pages(1)).await;
    r.install(&two.address()).await;
    finds(&r, "new number5", &["new5"]).await;
}

#[tokio::test]
async fn titles_of_other_profiles_and_disabled_addons_are_left_out() {
    let r = quick();
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    let id = r.install(&one.address()).await.install_id;
    finds(&r, "number5", &["top5"]).await;
    let turn = |on: bool| json!({"type": "updateAddon", "installId": id, "patch": {"enabled": on}});
    r.ok(turn(false)).await;
    let off = lists(&r, "number5").await;
    assert_eq!((off.state, off.items), (ListsState::Empty, Vec::new()));
    r.ok(turn(true)).await;
    assert_eq!(found(&r, "number5").await, ["top5"]);

    let first = r.snapshot().await.profiles[0].id.clone();
    r.ok(json!({"type": "createProfile", "name": "Other"}))
        .await;
    let profiles = r.snapshot().await.profiles;
    let other = profiles.iter().find(|p| p.name == "Other").unwrap();
    let switch = |id: &str| json!({"type": "switchProfile", "profileId": id});
    r.ok(switch(&other.id)).await;
    assert_eq!(found(&r, "number5").await, [] as [&str; 0]);
    r.ok(switch(&first)).await;
    assert_eq!(found(&r, "number5").await, ["top5"]);
    r.ok(json!({"type": "removeAddon", "installId": id})).await;
    assert_eq!(found(&r, "number5").await, [] as [&str; 0]);
}

#[tokio::test]
async fn an_addon_turned_off_is_not_read_on() {
    let slow = Pages {
        delay: Duration::from_millis(50),
        ..pages(50)
    };
    let one = addon("One", json!([catalog("top", &["skip"])]), slow).await;
    let r = quick();
    let id = r.install(&one.address()).await.install_id;
    finds(&r, "number5", &["top5"]).await;
    let patch = json!({"enabled": false});
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": patch}))
        .await;
    sleep(Duration::from_millis(100)).await;
    let before = asked_for_lists(&one).await.len();
    assert!(before < 10);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(asked_for_lists(&one).await.len(), before);
}

#[tokio::test]
async fn search_groups_leave_out_what_the_lists_have() {
    let r = quick();
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    r.install(&one.address()).await;
    finds(&r, "number5", &["top5"]).await;
    let two = addon("Two", json!([search_only()]), pages(1)).await;
    let answer = |text: &str, metas: Value| {
        let at = format!("/catalog/movie/find/search={text}.json");
        let two = &two;
        async move { two.reply(&at, json!({"metas": metas})).await }
    };
    let both = json!([film("top5", "Film number5"), film("x", "Number5 X")]);
    answer("number5", both).await;
    answer("number6", json!([film("top6", "Film number6")])).await;
    let mut other_kind = film("top7", "Film number7");
    other_kind["type"] = "series".into();
    answer("number7", json!([other_kind])).await;
    r.install(&two.address()).await;
    for (text, left) in [
        ("number5", vec!["x"]),
        ("number6", vec![]),
        ("number7", vec!["top7"]),
    ] {
        for id in ["first", "again"] {
            let id = format!("{id} {text}");
            let command = json!({"type": "search", "requestId": id, "text": text});
            let Reply::Search { groups } = r.ok(command).await else {
                panic!()
            };
            let group = match groups[0].status {
                LoadStatus::Loading => {
                    r.event(|event| match event {
                        AppEvent::SearchGroupChanged { request_id, group } if *request_id == id => {
                            Some(group.clone())
                        }
                        _ => None,
                    })
                    .await
                }
                _ => groups[0].clone(),
            };
            let ids: Vec<_> = group.items.iter().map(|item| item.id.as_str()).collect();
            assert_eq!((group.status, ids), (LoadStatus::Ready, left.clone()));
        }
    }
}

#[tokio::test]
async fn addon_search_results_are_not_saved() {
    let r = quick();
    let one = addon("One", json!([search_only()]), pages(1)).await;
    r.install(&one.address()).await;
    let command = json!({"type": "search", "requestId": "s", "text": "PRIVATEWORD"});
    r.ok(command).await;
    r.event(|event| matches!(event, AppEvent::SearchGroupChanged { .. }).then_some(()))
        .await;
    r.ok(json!({"type": "searchLists", "text": "PRIVATEWORD"}))
        .await;
    sleep(Duration::from_millis(100)).await;
    let result = lists(&r, "number5").await;
    assert_eq!(
        (result.state, result.items),
        (ListsState::Ready, Vec::new())
    );
    let data = std::fs::read(r.dir.path().join("app.db")).unwrap();
    assert!(!String::from_utf8_lossy(&data).contains("PRIVATEWORD"));
}

#[tokio::test]
async fn a_film_without_details_opens_from_its_list() {
    let r = quick();
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    let id = r.install(&one.address()).await.install_id;
    one.reply("/stream/movie/top5.json", play::sources(&["1080p"]))
        .await;
    finds(&r, "number5", &["top5"]).await;
    let reply = r
        .ok(json!({"type": "getMeta", "kind": "movie", "id": "top5"}))
        .await;
    let Reply::Meta { meta } = reply else {
        panic!("{reply:?}")
    };
    let Meta {
        preview,
        from_list,
        source_addon_id,
        videos,
        ..
    } = *meta;
    assert_eq!(
        (preview.name.as_str(), from_list),
        ("Film top number5", true)
    );
    assert_eq!((source_addon_id, videos.len()), (id, 0));
    let session = play::open(&r, "movie", "top5", None).await;
    play::session(&r, &session.session_id, |s| !s.streams.is_empty()).await;
    assert!(
        one.asked()
            .await
            .contains(&"/stream/movie/top5.json".to_owned())
    );

    let details = json!({"meta": film("top6", "Better name")});
    one.reply("/meta/movie/top6.json", details).await;
    let reply = r
        .ok(json!({"type": "getMeta", "kind": "movie", "id": "top6"}))
        .await;
    assert!(matches!(reply, Reply::Meta { meta } if !meta.from_list));
}

#[tokio::test]
async fn details_that_failed_are_not_said_to_be_missing() {
    let r = quick();
    let all = json!([catalog("top", &[])]);
    let one = addon("One", all, pages(1)).await;
    r.install(&one.address()).await;
    finds(&r, "number5", &["top5"]).await;
    let incomplete = async |id: &str| {
        let ask = json!({"type": "getMeta", "kind": "movie", "id": id});
        let Reply::Meta { meta } = r.ok(ask).await else {
            panic!("no details")
        };
        (meta.from_list, meta.incomplete)
    };
    assert_eq!(incomplete("top5").await, (true, false));
    one.answer("/meta/movie/top5.json", ResponseTemplate::new(503))
        .await;
    assert_eq!(incomplete("top5").await, (true, true));
}

#[tokio::test]
async fn only_kinds_without_episodes_open_from_a_list() {
    let r = quick();
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    let mut show = film("a", "Some Anime");
    show["type"] = "anime".into();
    let mut channel = film("c", "Some Channel");
    channel["type"] = "tv".into();
    let metas = json!({"metas": [show, channel]});
    one.reply("/catalog/movie/top.json", metas).await;
    r.install(&one.address()).await;
    finds(&r, "some anime", &["a"]).await;
    let error = r
        .error(json!({"type": "getMeta", "kind": "anime", "id": "a"}))
        .await;
    let message = "No installed addon has details about this title.";
    assert_eq!(error.message, message);
    r.ok(json!({"type": "getMeta", "kind": "tv", "id": "c"}))
        .await;
}

#[tokio::test]
async fn a_series_without_details_does_not() {
    let r = quick();
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    let mut series = film("s", "Some Series");
    series["type"] = "series".into();
    one.reply("/catalog/movie/top.json", json!({"metas": [series]}))
        .await;
    r.install(&one.address()).await;
    finds(&r, "some series", &["s"]).await;
    let error = r
        .error(json!({"type": "getMeta", "kind": "series", "id": "s"}))
        .await;
    let message = "None of your addons knows the episodes of this series.";
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::NotFound, message)
    );
    let error = r
        .error(json!({"type": "getMeta", "kind": "series", "id": "unknown"}))
        .await;
    assert_eq!(error.message, "Details about this title were not found.");
}

#[tokio::test]
async fn nothing_to_search_is_said() {
    let r = quick();
    assert_eq!(lists(&r, "film").await.state, ListsState::Empty);
    let streams = Addon::start(manifest("Links", json!({"resources": ["stream"]}))).await;
    r.install(&streams.address()).await;
    assert_eq!(lists(&r, "film").await.state, ListsState::Empty);
    let finds = addon("Finds", json!([search_only()]), pages(1)).await;
    r.install(&finds.address()).await;
    assert_eq!(lists(&r, "film").await.state, ListsState::Ready);
}

#[tokio::test]
async fn the_interface_hears_of_news_once_a_second_at_most() {
    let one = addon("One", json!([catalog("top", &["skip"])]), pages(50)).await;
    let r = quick();
    let since = Instant::now();
    r.install(&one.address()).await;
    ready(&r).await;
    let told = || {
        let events = r.events();
        events
            .iter()
            .filter(|event| matches!(event, AppEvent::ListsChanged))
            .count()
    };
    // Ten pages came, at once or over some seconds on a slow computer.
    let most = |since: Instant| 1 + usize::try_from(since.elapsed().as_secs()).unwrap();
    let before = told();
    assert!((1..=most(since)).contains(&before), "{before}");
    sleep(Duration::from_millis(1100)).await;
    let after = told();
    assert!(after >= 2, "the last news is never left out");
    assert!(after <= most(since), "{after}");
}

#[tokio::test]
async fn deleting_all_data_empties_it() {
    let slow = Pages {
        delay: Duration::from_millis(100),
        ..pages(50)
    };
    let one = addon("One", json!([catalog("top", &["skip"])]), slow).await;
    let r = quick();
    r.install(&one.address()).await;
    finds(&r, "number5", &["top5"]).await;
    r.ok(json!({"type": "deleteAllData"})).await;
    let asked = asked_for_lists(&one).await.len();
    sleep(Duration::from_millis(400)).await;
    assert!(asked_for_lists(&one).await.len() <= asked + 1);
    let result = lists(&r, "number5").await;
    assert_eq!(
        (result.state, result.items),
        (ListsState::Empty, Vec::new())
    );
}

fn without_picture(id: &str) -> Value {
    json!({"meta": {"id": id, "type": "movie", "name": "Film"}})
}

async fn save(r: &Rig, id: &str) {
    let command = json!({"type": "setInLibrary", "metaKind": "movie", "metaId": id,
        "name": "Film", "inLibrary": true});
    r.ok(command).await;
}

/// The picture of each saved title, and the other one.
async fn pictures(r: &Rig) -> Vec<(Option<String>, Option<String>)> {
    let saved = r.snapshot().await.library.into_iter();
    saved
        .map(|item| (item.meta.poster, item.meta.other_poster))
        .collect()
}

#[tokio::test]
async fn a_saved_title_gets_the_picture_from_a_list() {
    let r = quick();
    let one = addon("One", json!([catalog("top", &[])]), pages(1)).await;
    one.reply("/meta/movie/top5.json", without_picture("top5"))
        .await;
    // Saved before any list was read.
    let later = Arc::new(TempDir::new().unwrap());
    let r2 = rig_in(later.clone());
    r2.install(&one.address()).await;
    save(&r2, "top5").await;
    assert_eq!(pictures(&r2).await, [(None, None)]);
    drop(r2);
    let r2 = quick_in(later);
    finds(&r2, "number5", &["top5"]).await;
    let list = Some("https://img.example/p.jpg".to_owned());
    assert_eq!(pictures(&r2).await, [(list.clone(), None)]);

    // Its own comes first, and the other is there in case that one is gone.
    let own = json!({"meta": {"id": "top6", "type": "movie", "name": "Film",
        "poster": "https://img.example/own.jpg"}});
    one.reply("/meta/movie/top6.json", own).await;
    r.install(&one.address()).await;
    finds(&r, "number6", &["top6"]).await;
    save(&r, "top6").await;
    let own = Some("https://img.example/own.jpg".to_owned());
    assert_eq!(pictures(&r).await, [(own, list)]);
}

#[tokio::test]
async fn a_title_from_a_search_keeps_its_picture() {
    let r = quick();
    let one = addon("One", json!([search_only()]), pages(1)).await;
    one.reply("/meta/movie/x.json", without_picture("x")).await;
    let found = json!({"metas": [film("x", "Film")]});
    one.reply("/catalog/movie/find/search=film.json", found)
        .await;
    r.install(&one.address()).await;
    r.ok(json!({"type": "search", "requestId": "s", "text": "film"}))
        .await;
    r.event(|event| {
        matches!(event, AppEvent::SearchGroupChanged { group, .. } if !group.items.is_empty())
            .then_some(())
    })
    .await;
    let command = json!({"type": "getMeta", "kind": "movie", "id": "x"});
    let Reply::Meta { meta } = r.ok(command).await else {
        panic!()
    };
    let picture = Some("https://img.example/p.jpg".to_owned());
    assert_eq!(meta.preview.poster, picture);
    save(&r, "x").await;
    assert_eq!(pictures(&r).await, [(picture, None)]);
}
