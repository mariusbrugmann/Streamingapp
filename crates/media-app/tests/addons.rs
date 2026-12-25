//! Installing and managing addons.

mod common;

use std::sync::atomic::Ordering;

use common::{Addon, manifest, rig, rig_in};
use media_app::api::{AppEvent, ErrorCode, Health, Inspection, Reply, Tier, Warning};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

async fn inspect(r: &common::Rig, text: &str) -> Inspection {
    match r
        .ok(json!({"type": "inspectAddon", "target": {"type": "text", "text": text}}))
        .await
    {
        Reply::Inspection { inspection } => inspection,
        other => panic!("{other:?}"),
    }
}

fn addon_events(r: &common::Rig) -> Vec<usize> {
    let events = r.events();
    events
        .iter()
        .filter_map(|e| match e {
            AppEvent::AddonsChanged { addons, .. } => Some(addons.len()),
            _ => None,
        })
        .collect()
}

#[test]
fn newer_saved_data_asks_for_an_update() {
    let error = media_app::api::AppError::from(media_core::database::DatabaseError::Newer);
    assert_eq!(
        error.message,
        "This app is older than its saved data. Install the latest version."
    );
}

#[tokio::test]
async fn inspect_then_install() {
    let r = rig();
    let more = json!({
        "description": "Line\none\u{202e}", "logo": "data:image/png;base64,AA",
        "behaviorHints": {"adult": true, "p2p": true, "configurable": true},
    });
    let addon = Addon::start(manifest("Test \u{1b}addon", more)).await;
    let seen = inspect(&r, &addon.address()).await;
    assert_eq!(
        (seen.name.as_str(), seen.version.as_str()),
        ("Test addon", "1.2.3")
    );
    assert_eq!((seen.description.as_str(), seen.logo), ("Line\none", None));
    assert_eq!(
        seen.display_url.as_deref(),
        Some("http://127.0.0.1/…/manifest.json")
    );
    assert_eq!(seen.resources, ["stream", "meta", "catalog"]);
    assert_eq!(
        seen.warnings,
        [Warning::Adult, Warning::P2p, Warning::Insecure]
    );
    assert!(!seen.needs_configuration && seen.installed_as.is_none());
    let events = r.events();
    let about_updates = |e: &AppEvent| matches!(e, AppEvent::UpdateChanged { .. });
    assert!(r.addons().await.is_empty() && events.iter().all(about_updates));

    let item = r.install(&addon.address()).await;
    assert_eq!(addon_events(&r), [1]);
    assert_eq!(r.addons().await, std::slice::from_ref(&item));
    assert!(item.enabled && item.allow_probe && item.configurable);
    assert_eq!(
        (item.tier, item.timeout_ms, item.health),
        (Tier::Primary, 3000, Health::Ok)
    );
    assert!(!item.share_playback && !item.share_library && !item.pinned_for_meta);
    let again = inspect(&r, &addon.address()).await;
    assert_eq!(again.installed_as, Some(item.install_id));

    // It is still there after a restart.
    assert_eq!(rig_in(r.dir.clone()).addons().await.len(), 1);
}

#[tokio::test]
async fn each_bad_input_has_its_own_code() {
    let r = rig();
    let needs = json!({"behaviorHints": {"configurationRequired": true}});
    let needs = Addon::start(manifest("A", needs)).await;
    let page = Addon::start(json!({"hello": 1})).await;
    let broken = Addon::start(json!({})).await;
    broken
        .answer(
            "/manifest.json",
            ResponseTemplate::new(200).set_body_string("<p>"),
        )
        .await;
    let missing = Addon::start(json!({})).await;
    missing
        .answer("/manifest.json", ResponseTemplate::new(404))
        .await;
    let good = Addon::start(manifest("Good", json!({}))).await;
    r.install(&good.address()).await;
    for (text, code, retryable) in [
        ("", ErrorCode::BadAddress, false),
        ("not a link", ErrorCode::BadAddress, false),
        (
            "ftp://a.example/manifest.json",
            ErrorCode::BadAddress,
            false,
        ),
        (
            "http://a.example/SECRET/manifest.json",
            ErrorCode::BadAddress,
            false,
        ),
        (
            "http://127.0.0.1:1/SECRET/manifest.json",
            ErrorCode::Unreachable,
            true,
        ),
        (&missing.address(), ErrorCode::Unreachable, true),
        (&page.address(), ErrorCode::NotAManifest, false),
        (&broken.address(), ErrorCode::NotAManifest, false),
        ("{\"SECRET\": ", ErrorCode::BadJson, false),
        ("{\"id\": \"a\"}", ErrorCode::ManifestHasNoAddress, false),
        (&needs.address(), ErrorCode::NeedsConfiguration, false),
        (&good.address(), ErrorCode::AlreadyInstalled, false),
    ] {
        let error = r
            .error(json!({"type": "installAddon", "target": {"type": "text", "text": text}}))
            .await;
        assert_eq!((error.code, error.retryable), (code, retryable), "{text}");
        assert!(error.message.ends_with('.'), "{error:?}");
    }
    assert_eq!(r.addons().await.len(), 1);
}

#[tokio::test]
async fn needs_configuration_opens_its_page() {
    let r = rig();
    let needs = json!({"behaviorHints": {"configurationRequired": true}});
    let addon = Addon::start(manifest("A", needs)).await;
    assert!(inspect(&r, &addon.address()).await.needs_configuration);
    let page = format!("{}/SECRET/configure", addon.0.uri());
    let target = json!({"type": "text", "text": addon.address()});
    r.ok(json!({"type": "openConfiguration", "target": target}))
        .await;
    assert_eq!(*r.opened.lock().unwrap(), [page]);
    assert!(r.addons().await.is_empty());

    let good = Addon::start(manifest(
        "B",
        json!({"behaviorHints": {"configurable": true}}),
    ))
    .await;
    let id = r.install(&good.address()).await.install_id;
    let target = json!({"type": "installed", "installId": id});
    r.ok(json!({"type": "openConfiguration", "target": target}))
        .await;
    assert_eq!(r.opened.lock().unwrap().len(), 2);

    let target = json!({"type": "text", "text": snippet().to_string()});
    let error = r
        .error(json!({"type": "openConfiguration", "target": target}))
        .await;
    assert_eq!(error.code, ErrorCode::InvalidValue);
}

fn snippet() -> Value {
    json!({"manifest": manifest("Pasted", json!({})), "responses": {}})
}

#[tokio::test]
async fn pasted_snippet_installs() {
    let r = rig();
    let item = r.install(&snippet().to_string()).await;
    assert_eq!((item.name.as_str(), item.display_url), ("Pasted", None));
    assert!(!item.configurable && item.warnings.is_empty());
}

#[tokio::test]
async fn change_reorder_pin_remove() {
    let r = rig();
    let one = Addon::start(manifest("One", json!({}))).await;
    let two = Addon::start(manifest("Two", json!({}))).await;
    let one = r.install(&one.address()).await.install_id;
    let two = r.install(&two.address()).await.install_id;
    let names = async || -> Vec<String> { r.addons().await.into_iter().map(|a| a.name).collect() };
    r.ok(json!({"type": "reorderAddons", "installIds": [two, one]}))
        .await;
    assert_eq!(names().await, ["Two", "One"]);

    let patch = json!({"tier": "backup", "enabled": false, "sharePlayback": true});
    let reply = r
        .ok(json!({"type": "updateAddon", "installId": one, "patch": patch}))
        .await;
    let Reply::Addon { addon } = reply else {
        panic!()
    };
    assert_eq!((addon.tier, addon.timeout_ms), (Tier::Backup, 5000));
    assert!(!addon.enabled && addon.share_playback && addon.allow_probe);
    let patch = json!({"timeoutMs": 9000});
    let error = r
        .error(json!({"type": "updateAddon", "installId": one, "patch": patch}))
        .await;
    assert_eq!(error.code, ErrorCode::InvalidValue);

    r.ok(json!({"type": "pinMetaAddon", "installId": one}))
        .await;
    let pinned: Vec<bool> = r.addons().await.iter().map(|a| a.pinned_for_meta).collect();
    assert_eq!(pinned, [false, true]);
    r.ok(json!({"type": "pinMetaAddon", "installId": null}))
        .await;
    assert!(r.addons().await.iter().all(|a| !a.pinned_for_meta));

    r.ok(json!({"type": "removeAddon", "installId": one})).await;
    assert_eq!(names().await, ["Two"]);
    for command in [
        json!({"type": "removeAddon", "installId": one}),
        json!({"type": "updateAddon", "installId": one, "patch": {}}),
        json!({"type": "refreshAddon", "installId": one}),
        json!({"type": "reorderAddons", "installIds": [one]}),
        json!({"type": "pinMetaAddon", "installId": one}),
        json!({"type": "openConfiguration", "target": {"type": "installed", "installId": one}}),
    ] {
        assert_eq!(r.error(command).await.code, ErrorCode::NotFound);
    }
    // Two installs, a new order, a change, two pins and a removal.
    assert_eq!(addon_events(&r), [1, 2, 2, 2, 2, 2, 1]);
}

#[tokio::test]
async fn removing_works_when_the_addon_is_offline() {
    let r = rig();
    let addon = Addon::start(manifest("A", json!({}))).await;
    let id = r.install(&addon.address()).await.install_id;
    drop(addon);
    r.ok(json!({"type": "removeAddon", "installId": id})).await;
    assert!(r.addons().await.is_empty());
}

async fn refresh(r: &common::Rig, id: &str) -> Health {
    match r.ok(json!({"type": "refreshAddon", "installId": id})).await {
        Reply::Addon { addon } => addon.health,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn refresh_reports_new_resources() {
    let r = rig();
    let addon = Addon::start(manifest("A", json!({}))).await;
    let id = r.install(&addon.address()).await.install_id;
    addon
        .reply("/manifest.json", manifest("New name", json!({})))
        .await;
    assert_eq!(
        refresh(&r, &id).await,
        Health::Ok,
        "a new name asks for nothing more"
    );
    assert_eq!(r.addons().await[0].name, "New name");
    let more = json!({"resources": ["stream", "subtitles"]});
    addon.reply("/manifest.json", manifest("A", more)).await;
    assert_eq!(refresh(&r, &id).await, Health::Changed);
    assert_eq!(r.addons().await[0].resources, ["stream", "subtitles"]);
    assert_eq!(refresh(&r, &id).await, Health::Changed, "still not seen");
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": {}}))
        .await;
    assert_eq!(r.addons().await[0].health, Health::Ok);
    let needs = json!({"behaviorHints": {"configurationRequired": true}});
    addon.reply("/manifest.json", manifest("A", needs)).await;
    assert_eq!(refresh(&r, &id).await, Health::NeedsConfiguration);
}

#[tokio::test]
async fn offline_refresh_keeps_the_addon() {
    let r = rig();
    let addon = Addon::start(manifest("A", json!({}))).await;
    let id = r.install(&addon.address()).await.install_id;
    addon
        .answer("/manifest.json", ResponseTemplate::new(503))
        .await;
    assert_eq!(refresh(&r, &id).await, Health::Unreachable);
    assert_eq!(r.addons().await[0].name, "A");
    addon
        .reply("/manifest.json", manifest("A", json!({})))
        .await;
    assert_eq!(refresh(&r, &id).await, Health::Ok);
}

#[tokio::test]
async fn a_failed_registration_leaves_the_setting_off() {
    let r = rig();
    assert!(!r.snapshot().await.settings.open_stremio_links);
    r.links.broken.store(true, Ordering::SeqCst);
    let error = r.set(json!({"openStremioLinks": true})).await.unwrap_err();
    assert_eq!(
        error.message,
        "Windows did not let the app open these links."
    );
    assert!(!r.snapshot().await.settings.open_stremio_links);
    r.links.broken.store(false, Ordering::SeqCst);
    r.set(json!({"openStremioLinks": true})).await.unwrap();
    // Only changed when it changes, and made sure of at each start.
    r.set(json!({"playback": {"quality": 720}})).await.unwrap();
    assert_eq!(*r.links.calls.lock().unwrap(), [true]);
    let r = rig_in(r.dir.clone());
    assert!(r.snapshot().await.settings.open_stremio_links);
    assert_eq!(*r.links.calls.lock().unwrap(), [true]);
    r.ok(json!({"type": "deleteAllData"})).await;
    assert_eq!(*r.links.calls.lock().unwrap(), [true, false]);
    let r = rig_in(r.dir.clone());
    assert!(r.links.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_link_received_before_the_page_is_ready_is_in_the_snapshot() {
    let r = rig();
    let link = "stremio://addon.example/key/manifest.json";
    r.app.receive_link(link);
    assert_eq!(r.snapshot().await.received_link, None, "nobody wants them");
    r.set(json!({"openStremioLinks": true})).await.unwrap();
    r.take_events();
    r.app.receive_link(link);
    assert_eq!(r.snapshot().await.received_link.as_deref(), Some(link));
    let told = AppEvent::LinkReceived { text: link.into() };
    assert_eq!(r.take_events(), [told]);
    r.ok(json!({"type": "dismissLink"})).await;
    assert_eq!(r.snapshot().await.received_link, None);
}

#[tokio::test]
async fn a_link_that_is_no_addon_is_refused() {
    let r = rig();
    r.set(json!({"openStremioLinks": true})).await.unwrap();
    r.take_events();
    let long = format!("stremio://addon.example/{}/manifest.json", "a".repeat(8000));
    for text in [
        "stremio:///detail/movie/x",
        "stremio://",
        "--flag",
        "https://addon.example/manifest.json",
        &long,
    ] {
        r.app.receive_link(text);
        assert_eq!(r.snapshot().await.received_link, None, "{text}");
    }
    assert_eq!(r.take_events(), []);
}
