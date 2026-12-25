//! Lists of other addons that an installed addon supplies.

mod common;

use common::{Addon, Rig, manifest, rig};
use media_app::api::{AddonListInfo, ErrorCode, ListedItem, Reply, Warning};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

const AT: &str = "/addon_catalog/all/community.json";

fn lists() -> Value {
    json!({"addonCatalogs": [
        {"type": "all", "id": "community", "name": "Community\u{202e}"},
        {"type": "all", "id": "community", "name": "The same again"},
    ]})
}

fn listed(other: &Addon, name: &str) -> Value {
    json!({"addons": [
        {"transportUrl": "file:///c:/x", "manifest": manifest("Bad", json!({}))},
        {"transportName": "http", "transportUrl": other.address(),
            "manifest": manifest(name, json!({"description": "From the list"}))},
    ]})
}

/// An installed addon that lists another one.
async fn with_list(r: &Rig) -> (Addon, Addon, String) {
    let other = Addon::start(manifest("Its own name", json!({}))).await;
    let lister = Addon::start(manifest("Lister", lists())).await;
    lister.reply(AT, listed(&other, "Listed\u{1b} name")).await;
    let id = r.install(&lister.address()).await.install_id;
    (lister, other, id)
}

fn get(install_id: &str) -> Value {
    json!({"type": "getAddonList", "installId": install_id, "kind": "all", "id": "community"})
}

async fn list(r: &Rig, install_id: &str) -> (String, Vec<ListedItem>) {
    match r.ok(get(install_id)).await {
        Reply::AddonList { list_id, items } => (list_id, items),
        other => panic!("{other:?}"),
    }
}

fn target(list_id: &str, index: usize) -> Value {
    json!({"type": "listed", "listId": list_id, "index": index})
}

#[tokio::test]
async fn a_listed_addon_installs_without_showing_its_address() {
    let r = rig();
    let (_lister, other, id) = with_list(&r).await;
    assert_eq!(
        r.addons().await[0].lists,
        [AddonListInfo {
            kind: "all".into(),
            id: "community".into(),
            name: "Community".into(),
        }]
    );

    let reply = r.ok(get(&id)).await;
    assert!(!serde_json::to_string(&reply).unwrap().contains("SECRET"));
    let (list_id, items) = list(&r, &id).await;
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(
        (&*item.name, &*item.description),
        ("Listed name", "From the list")
    );
    assert_eq!(item.display_url, "http://127.0.0.1/…/manifest.json");
    assert_eq!(item.warnings, [Warning::Insecure]);
    assert_eq!(item.installed_as, None);
    assert!(
        other.asked().await.is_empty(),
        "only the list was asked for"
    );

    // The addon itself says what it is, not the list.
    let target = target(&list_id, 0);
    let seen = r
        .ok(json!({"type": "inspectAddon", "target": target}))
        .await;
    let Reply::Inspection { inspection } = &seen else {
        panic!("{seen:?}")
    };
    assert_eq!(inspection.name, "Its own name");
    assert_eq!(other.asked().await, ["/manifest.json"]);
    assert_eq!(r.addons().await.len(), 1, "nothing was installed yet");

    let installed = r
        .ok(json!({"type": "installAddon", "target": target}))
        .await;
    let Reply::Addon { addon } = &installed else {
        panic!("{installed:?}")
    };
    let (_, items) = list(&r, &id).await;
    assert_eq!(items[0].installed_as.as_ref(), Some(&addon.install_id));
    for shown in [json!(seen), json!(installed), json!(r.events())] {
        assert!(!shown.to_string().contains("SECRET"));
    }
}

async fn is_forgotten(r: &Rig, list_id: &str) {
    for command in ["inspectAddon", "installAddon"] {
        let error = r
            .error(json!({"type": command, "target": target(list_id, 0)}))
            .await;
        assert_eq!(
            (error.code, &*error.message),
            (ErrorCode::NotFound, "Open the list again.")
        );
    }
}

#[tokio::test]
async fn a_forgotten_list_is_refused() {
    let r = rig();
    let (lister, _other, id) = with_list(&r).await;
    let mut ids = Vec::new();
    for _ in 0..5 {
        ids.push(list(&r, &id).await.0);
    }
    is_forgotten(&r, &ids[0]).await;
    r.ok(json!({"type": "inspectAddon", "target": target(&ids[1], 0)}))
        .await;
    let error = r
        .error(json!({"type": "inspectAddon", "target": target(&ids[1], 1)}))
        .await;
    assert_eq!(error.code, ErrorCode::NotFound);

    r.ok(json!({"type": "removeAddon", "installId": id})).await;
    is_forgotten(&r, &ids[4]).await;

    let id = r.install(&lister.address()).await.install_id;
    let (list_id, _) = list(&r, &id).await;
    r.ok(json!({"type": "deleteAllData"})).await;
    is_forgotten(&r, &list_id).await;
}

#[tokio::test]
async fn a_list_belongs_to_its_addon() {
    let r = rig();
    let plain = Addon::start(manifest("Plain", json!({}))).await;
    let id = r.install(&plain.address()).await.install_id;
    let before = plain.asked().await.len();
    assert_eq!(r.error(get(&id)).await.code, ErrorCode::NotFound);
    assert_eq!(r.error(get("nobody")).await.code, ErrorCode::NotFound);
    assert_eq!(plain.asked().await.len(), before);
}

#[tokio::test]
async fn a_list_that_does_not_come_can_be_tried_again() {
    let r = rig();
    let (lister, _other, id) = with_list(&r).await;
    lister.answer(AT, ResponseTemplate::new(500)).await;
    let error = r.error(get(&id)).await;
    assert_eq!(
        (error.code, error.retryable),
        (ErrorCode::Unreachable, true)
    );
    lister.reply(AT, json!({"something": "else"})).await;
    assert!(list(&r, &id).await.1.is_empty());
}

#[tokio::test]
async fn a_listed_addon_can_be_set_up_on_its_own_page() {
    let r = rig();
    let (_lister, _other, id) = with_list(&r).await;
    let (list_id, _) = list(&r, &id).await;
    let command = json!({"type": "openConfiguration", "target": target(&list_id, 0)});
    r.ok(command).await;
    let opened = r.opened.lock().unwrap().clone();
    assert!(opened[0].ends_with("/SECRET/configure"));
}
