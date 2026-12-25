//! Several addon setups, and moving them to another computer.

mod common;

use std::fs;

use common::{Addon, Rig, manifest, play::*, rig};
use media_app::api::{
    AppEvent, AppSnapshot, ErrorCode, ImportedAddon, PlayerPhase, ProfileItem, Reply,
};
use serde_json::{Value, json};

async fn create(r: &Rig, name: &str) -> ProfileItem {
    r.ok(json!({"type": "createProfile", "name": name})).await;
    active(&r.snapshot().await)
}

fn active(snapshot: &AppSnapshot) -> ProfileItem {
    let mut active = snapshot.profiles.iter().filter(|p| p.active);
    let found = active.next().unwrap().clone();
    assert!(active.next().is_none());
    found
}

async fn switch(r: &Rig, id: &str) {
    r.ok(json!({"type": "switchProfile", "profileId": id}))
        .await;
}

async fn export(r: &Rig, id: &str, with_links: bool) -> String {
    let command = json!({"type": "exportProfile", "profileId": id, "withLinks": with_links});
    match r.ok(command).await {
        Reply::SavedFile { name } => name,
        other => panic!("{other:?}"),
    }
}

fn read(r: &Rig, name: &str) -> String {
    fs::read_to_string(r.dir.path().join("downloads").join(name)).unwrap()
}

fn with_catalog(name: &str) -> Value {
    manifest(
        name,
        json!({"id": name, "catalogs": [{"type": "movie", "id": "top", "name": "Top"}]}),
    )
}

#[tokio::test]
async fn switching_changes_addons_filters_and_catalogs() {
    let r = rig();
    let addon = Addon::start(with_catalog("Films")).await;
    r.install(&addon.address()).await;
    r.ok(json!({"type": "setFilters", "filters": {"maxResolution": 1080}}))
        .await;
    let first = active(&r.snapshot().await);
    assert_eq!((first.name.as_str(), first.addon_count), ("Default", 1));
    assert_eq!(first.only_here, ["Films"]);
    create(&r, "Empty").await;
    let empty = r.snapshot().await;
    assert!(empty.addons.is_empty() && empty.catalogs.is_empty());
    assert_eq!(empty.filters.max_resolution, None);

    r.take_events();
    switch(&r, &first.id).await;
    let now = r.snapshot().await;
    assert_eq!((now.addons.len(), now.catalogs.len()), (1, 1));
    assert_eq!(now.filters.max_resolution, Some(1080));
    match &r.events()[..] {
        [
            AppEvent::ProfilesChanged { profiles },
            AppEvent::AddonsChanged { addons, catalogs },
            AppEvent::FiltersChanged { filters },
        ] => {
            assert_eq!((profiles, addons), (&now.profiles, &now.addons));
            assert_eq!((catalogs, filters), (&now.catalogs, &now.filters));
        }
        other => panic!("{other:#?}"),
    }
    let gone = json!({"type": "switchProfile", "profileId": "99"});
    assert_eq!(r.error(gone).await.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn profiles_are_renamed_duplicated_and_deleted() {
    let r = rig();
    let addon = Addon::start(with_catalog("Films")).await;
    r.install(&addon.address()).await;
    let first = active(&r.snapshot().await);
    r.ok(json!({"type": "duplicateProfile", "profileId": first.id, "name": "Copy"}))
        .await;
    let copy = active(&r.snapshot().await);
    assert_eq!((copy.name.as_str(), copy.addon_count), ("Copy", 1));
    assert!(copy.only_here.is_empty());
    r.ok(json!({"type": "renameProfile", "profileId": copy.id, "name": "Mine"}))
        .await;
    let taken = json!({"type": "renameProfile", "profileId": copy.id, "name": "default"});
    assert_eq!(r.error(taken).await.code, ErrorCode::InvalidValue);
    r.ok(json!({"type": "deleteProfile", "profileId": copy.id}))
        .await;
    let now = r.snapshot().await;
    assert_eq!(now.profiles.len(), 1);
    assert_eq!((active(&now), now.addons.len()), (first.clone(), 1));
    let last = json!({"type": "deleteProfile", "profileId": first.id});
    assert_eq!(r.error(last).await.code, ErrorCode::InvalidValue);
}

#[tokio::test]
async fn a_film_goes_on_when_the_profile_changes() {
    let r = rig();
    let _old = library(&r).await;
    let id = open(&r, "series", "s", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    create(&r, "Second").await;
    let new = Addon::start(manifest("New", json!({"id": "new"}))).await;
    new.reply("/stream/series/s2.json", sources(&["new"])).await;
    r.install(&new.address()).await;
    a_while().await;
    let now = r.snapshot().await.player;
    assert_eq!((now.phase, loaded(&r).len()), (PlayerPhase::Playing, 1));
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    assert_eq!(loaded(&r)[1], "new");
}

/// An addon that hears what is played.
async fn listener(r: &Rig, id: &str) -> Addon {
    let addon = Addon::start(manifest(id, json!({"id": id, "resources": ["player"]}))).await;
    let id = r.install(&addon.address()).await.install_id;
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": {"sharePlayback": true}}))
        .await;
    addon
}

/// The actions it heard, once there are this many.
async fn heard(addon: &Addon, count: usize) -> Vec<String> {
    for _ in 0..300 {
        if addon.asked().await.len() > count {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    a_while().await;
    let asked = addon.asked().await;
    let events = asked.iter().filter_map(|at| at.split_once("action="));
    events
        .map(|(_, rest)| rest.split('&').next().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn an_addon_told_about_the_start_is_told_about_the_stop() {
    let r = rig();
    let _library = library(&r).await;
    let old = listener(&r, "old").await;
    let stopped = listener(&r, "stopped").await;
    let first = active(&r.snapshot().await);
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    assert_eq!(heard(&old, 1).await, ["start"]);
    // Whoever is no longer allowed to hear it hears nothing more.
    let ids = r.addons().await;
    let off = &ids.iter().find(|a| a.name == "stopped").unwrap().install_id;
    r.ok(json!({"type": "updateAddon", "installId": off, "patch": {"sharePlayback": false}}))
        .await;
    create(&r, "Second").await;
    let new = listener(&r, "new").await;
    r.ok(json!({"type": "stop"})).await;
    assert_eq!(heard(&old, 2).await, ["start", "stop"]);
    assert_eq!(heard(&stopped, 1).await, ["start"]);
    assert_eq!(heard(&new, 0).await, [""; 0]);
    // The next video belongs to the profile that is active when it starts.
    switch(&r, &first.id).await;
    let id = open(&r, "series", "s", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    assert_eq!(heard(&old, 3).await, ["start", "stop", "start"]);
}

#[tokio::test]
async fn an_export_can_be_imported() {
    let r = rig();
    let films = Addon::start(with_catalog("Films")).await;
    r.install(&films.address()).await;
    r.ok(json!({"type": "setFilters", "filters": {"hdr": "never"}}))
        .await;
    let id = active(&r.snapshot().await).id;
    let with_links = read(&r, &export(&r, &id, true).await);
    let without = read(&r, &export(&r, &id, false).await);
    assert!(with_links.contains("SECRET") && !without.contains("SECRET"));

    let other = rig();
    for (text, included) in [(&with_links, true), (&without, false)] {
        let preview = other
            .ok(json!({"type": "inspectImport", "text": text}))
            .await;
        let addons = vec![ImportedAddon {
            name: "Films".into(),
            included,
        }];
        let name = "Default".into();
        assert_eq!(preview, Reply::ImportPreview { name, addons });
    }
    assert_eq!(other.snapshot().await.profiles.len(), 1, "nothing is saved");

    other
        .ok(json!({"type": "importProfile", "text": with_links, "name": "Imported"}))
        .await;
    let now = other.snapshot().await;
    assert_eq!(active(&now).name, "Imported");
    assert_eq!(serde_json::to_value(&now.filters).unwrap()["hdr"], "never");
    let row = &now.catalogs[0];
    films
        .reply(
            "/catalog/movie/top.json",
            json!({"metas": [{"id": "m", "type": "movie", "name": "Film"}]}),
        )
        .await;
    let page = json!({"type": "getCatalog", "installId": row.install_id, "kind": "movie",
        "id": "top", "genre": null, "skip": 0});
    let Reply::Catalog { items, .. } = other.ok(page).await else {
        panic!()
    };
    assert_eq!(items[0].name, "Film");

    other
        .ok(json!({"type": "importProfile", "text": without, "name": "Third"}))
        .await;
    let missing = &active(&other.snapshot().await).missing;
    assert_eq!((missing.len(), missing[0].name.as_str()), (1, "Films"));
    let forget = json!({"type": "forgetMissing", "addonId": missing[0].addon_id});
    other.ok(forget).await;
    assert!(active(&other.snapshot().await).missing.is_empty());
}

#[tokio::test]
async fn a_failed_import_changes_nothing() {
    let r = rig();
    let addon = Addon::start(with_catalog("Films")).await;
    r.install(&addon.address()).await;
    let id = active(&r.snapshot().await).id;
    let text = read(&r, &export(&r, &id, true).await);
    let mut before = r.snapshot().await;
    r.take_events();
    for (text, name) in [
        (text.as_str(), "DEFAULT"),
        (text.as_str(), ""),
        ("{}", "New"),
    ] {
        let import = json!({"type": "importProfile", "text": text, "name": name});
        assert_eq!(r.error(import).await.code, ErrorCode::InvalidValue);
    }
    let now = r.snapshot().await;
    // It counts how often the player was asked.
    before.player.revision = now.player.revision;
    assert_eq!(now, before);
    assert!(r.events().is_empty());
}

#[tokio::test]
async fn impossible_filters_in_a_file_are_dropped() {
    let r = rig();
    let text = json!({"kind": "media-client-profile", "version": 1, "name": "x", "addons": [],
        "filters": {"minResolution": 2160, "maxResolution": 720}});
    r.ok(json!({"type": "importProfile", "text": text.to_string(), "name": "x"}))
        .await;
    assert_eq!(r.snapshot().await.filters.min_resolution, None);
}

#[tokio::test]
async fn saving_never_replaces_a_file() {
    let r = rig();
    let films = create(&r, "Films").await.id;
    assert_eq!(export(&r, &films, true).await, "Films.profile.json");
    assert_eq!(export(&r, &films, true).await, "Films (2).profile.json");
    for (name, file) in [
        ("CON", "_CON.profile.json"),
        ("Lpt1.x", "_Lpt1.x.profile.json"),
        ("a/b\\c:d", "a_b_c_d.profile.json"),
        ("...", "Profile.profile.json"),
        ("..\\up", ".._up.profile.json"),
        ("Vol. 1 ", "Vol. 1.profile.json"),
    ] {
        let id = create(&r, name).await.id;
        assert_eq!(export(&r, &id, false).await, file);
        read(&r, file);
    }
    let folder = r.dir.path().join("downloads");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 8);
    fs::remove_dir_all(folder).unwrap();
    let gone = json!({"type": "exportProfile", "profileId": films, "withLinks": false});
    let error = r.error(gone).await;
    assert_eq!(error.code, ErrorCode::Storage);
    let folder = r.dir.path().to_str().unwrap();
    assert!(error.message.ends_with('.') && !error.message.contains(folder));
}

#[tokio::test]
async fn an_addon_lands_in_the_profile_it_was_meant_for() {
    let r = rig();
    let addon = Addon::start(with_catalog("Films")).await;
    slowly(&addon, "/manifest.json", with_catalog("Films")).await;
    let default = active(&r.snapshot().await).id;
    let command =
        json!({"type": "installAddon", "target": {"type": "text", "text": addon.address()}});
    let (installed, ()) = tokio::join!(r.send(command), async {
        a_while().await;
        create(&r, "Kids").await;
    });
    assert!(matches!(installed.unwrap(), Reply::Addon { addon } if addon.name == "Films"));
    assert!(r.addons().await.is_empty());
    switch(&r, &default).await;
    assert_eq!(r.addons().await.len(), 1);
}

#[tokio::test]
async fn details_come_from_the_addons_of_the_profile() {
    let r = rig();
    let default = active(&r.snapshot().await).id;
    let _addon = library(&r).await;
    create(&r, "Without details").await;
    let get = json!({"type": "getMeta", "kind": "series", "id": "s"});
    r.error(get).await;
    switch(&r, &default).await;
    // Which episode comes first is known only from the details.
    let opened = open(&r, "series", "s", None).await;
    assert_eq!(opened.video_id, "s1");
}
