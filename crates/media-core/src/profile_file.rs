//! A profile as a file, to move it to another computer. The file comes from anywhere, so nothing
//! in it is trusted.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    input::{AddonInput, AddonUrl, Snippet},
    json,
    manifest::Manifest,
    ranking::Filters,
    registry::{
        AddonChoices, InstalledAddon, LONGEST_NAME, MissingAddon, NewProfile, check_timeout,
    },
};

const KIND: &str = "media-client-profile";
const VERSION: u64 = 1;
const LARGEST: usize = 10 * 1024 * 1024;
const MOST_ADDONS: usize = 500;
const LONGEST_ADDON_TEXT: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProfileFileError {
    #[error("This file is too large to be a profile.")]
    TooLarge,
    #[error("This file is not a profile from this app.")]
    NotAProfile,
    #[error("This profile was made by a newer version of the app. Install the latest version.")]
    Newer,
}

#[derive(Serialize)]
struct File<'a> {
    kind: &'a str,
    version: u64,
    name: &'a str,
    filters: &'a Filters,
    addons: Vec<Entry<'a>>,
}

#[derive(Serialize)]
struct Entry<'a> {
    id: &'a str,
    name: &'a str,
    choices: AddonChoices,
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    snippet: Option<&'a Snippet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<Value>,
}

/// Links often hold private keys, so they are written only when asked for.
pub fn write(
    profile: &str,
    filters: &Filters,
    addons: &[InstalledAddon],
    pinned: Option<&str>,
    missing: &[MissingAddon],
    with_links: bool,
) -> String {
    let installed = addons.iter().map(|addon| {
        let (link, snippet) = match &addon.input {
            AddonInput::Url(url) => (Some(url.expose()), None),
            AddonInput::Snippet(snippet) => (None, Some(snippet)),
        };
        Entry {
            id: &addon.manifest.id,
            name: &addon.manifest.name,
            choices: AddonChoices {
                enabled: addon.enabled,
                tier: addon.tier,
                timeout_ms: u32::try_from(addon.timeout.as_millis()).unwrap_or(u32::MAX),
                allow_probe: addon.allow_probe,
                pinned: pinned == Some(addon.install_id.as_str()),
            },
            link: link.filter(|_| with_links),
            snippet: snippet.filter(|_| with_links),
            manifest: with_links.then(|| addon.manifest.to_value()),
        }
    });
    let missing = missing.iter().map(|addon| Entry {
        id: &addon.addon_id,
        name: &addon.name,
        choices: addon.choices.clone(),
        link: None,
        snippet: None,
        manifest: None,
    });
    let file = File {
        kind: KIND,
        version: VERSION,
        name: profile,
        filters,
        addons: installed.chain(missing).collect(),
    };
    serde_json::to_string_pretty(&file).expect("every key is text")
}

/// An addon that cannot be used as it is written becomes a missing one.
pub fn read(text: &str) -> Result<NewProfile, ProfileFileError> {
    if text.len() > LARGEST {
        return Err(ProfileFileError::TooLarge);
    }
    // Some editors put a mark at the start.
    let text = text.trim_start_matches('\u{feff}');
    let file: Value = serde_json::from_str(text).map_err(|_| ProfileFileError::NotAProfile)?;
    let version = file["version"].as_u64().unwrap_or(0);
    if file["kind"] != KIND || version == 0 {
        return Err(ProfileFileError::NotAProfile);
    }
    if version > VERSION {
        return Err(ProfileFileError::Newer);
    }
    let entries = file["addons"].as_array().map_or(&[][..], Vec::as_slice);
    if entries.len() > MOST_ADDONS {
        return Err(ProfileFileError::NotAProfile);
    }
    let name = clean(file["name"].as_str().unwrap_or_default(), LONGEST_NAME);
    let mut profile = NewProfile {
        name: name.unwrap_or_else(|| "Imported profile".to_owned()),
        filters: Filters::deserialize(&file["filters"]).unwrap_or_default(),
        addons: Vec::new(),
        missing: Vec::new(),
    };
    let mut is_pinned = false;
    for entry in entries {
        let (mut choices, are_good) = read_choices(entry);
        // Only one can be asked first.
        choices.pinned &= !is_pinned;
        is_pinned |= choices.pinned;
        let addon = read_addon(entry).filter(|(input, _)| {
            are_good && profile.addons.iter().all(|(other, ..)| other != input)
        });
        if let Some((input, manifest)) = addon {
            profile.addons.push((input, manifest, choices));
        } else if let Some(addon_id) = json::string(entry, "id")
            && addon_id.chars().count() <= LONGEST_ADDON_TEXT
        {
            let name = clean(
                entry["name"].as_str().unwrap_or(&addon_id),
                LONGEST_ADDON_TEXT,
            );
            profile.missing.push(MissingAddon {
                name: name.unwrap_or_else(|| "Unnamed addon".to_owned()),
                addon_id,
                choices,
            });
        }
    }
    Ok(profile)
}

/// Also says whether they could be used as they are written.
fn read_choices(entry: &Value) -> (AddonChoices, bool) {
    let Some(written) = entry.get("choices") else {
        return (AddonChoices::default(), true);
    };
    let Ok(mut choices) = AddonChoices::deserialize(written) else {
        return (AddonChoices::default(), false);
    };
    let is_good = check_timeout(Duration::from_millis(choices.timeout_ms.into())).is_ok();
    if !is_good {
        choices.timeout_ms = AddonChoices::default().timeout_ms;
    }
    (choices, is_good)
}

fn read_addon(entry: &Value) -> Option<(AddonInput, Manifest)> {
    let input = match json::string(entry, "link") {
        Some(link) => AddonInput::Url(AddonUrl::parse(&link).ok()?),
        None => AddonInput::Snippet(Snippet::deserialize(entry.get("snippet")?).ok()?),
    };
    let manifest = Manifest::from_value(entry.get("manifest")?).ok()?;
    let is_ready = !manifest.behavior_hints.configuration_required;
    is_ready.then_some((input, manifest))
}

/// One line of text that shows as it is. `None` when nothing is left.
fn clean(text: &str, max_chars: usize) -> Option<String> {
    let is_visible = |c: &char| {
        // Direction overrides and isolates, and a mark that shows as nothing.
        !c.is_control()
            && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let kept: String = text.chars().filter(is_visible).collect();
    let short: String = kept.trim().chars().take(max_chars).collect();
    let short = short.trim_end();
    (!short.is_empty()).then(|| short.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::{
        database::Database,
        input::parse_input,
        ranking::HdrRule,
        registry::{AddonPatch, Registry, SecretBox, SecretError, Tier},
        stream_text::ReleaseType,
    };

    struct PlainBox;
    impl SecretBox for PlainBox {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(plain.to_vec())
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(sealed.to_vec())
        }
    }

    fn open(dir: &TempDir) -> Registry {
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        Registry::new(db, Arc::new(PlainBox)).unwrap()
    }

    fn manifest(id: &str) -> Manifest {
        Manifest::from_value(&json!({
            "id": id, "name": format!("Addon {id}"), "logo": "https://img.example/SECRET3.png",
            "types": ["movie"], "idPrefixes": ["tt"], "resources": ["meta", {"name": "stream"}],
            "catalogs": [{"type": "movie", "id": "top", "extraSupported": ["skip"]}]
        }))
        .unwrap()
    }

    fn export(r: &Registry, with_links: bool) -> String {
        let active = r.profiles().unwrap().into_iter().find(|p| p.active);
        r.export_profile(active.unwrap().id, with_links).unwrap().1
    }

    /// A profile with everything a profile can have.
    fn full(r: &Registry) {
        let missing = MissingAddon {
            addon_id: "gone".into(),
            name: "Gone".into(),
            choices: AddonChoices {
                tier: Tier::Backup,
                timeout_ms: 5000,
                ..AddonChoices::default()
            },
        };
        r.add_profile(NewProfile {
            name: "Films".into(),
            filters: Filters {
                min_resolution: Some(720),
                max_resolution: Some(2160),
                max_size_bytes: Some(9_000_000_000),
                min_mbps: Some(0.5),
                max_mbps: Some(80.0),
                languages: vec!["eng".into()],
                hdr: HdrRule::Never,
                blocked_codecs: vec!["AV1".into()],
                blocked_releases: vec![ReleaseType::Cam],
                blocked_words: vec!["3D".into()],
                allow_torrents: false,
            },
            addons: Vec::new(),
            missing: vec![missing],
        })
        .unwrap();
        let link = parse_input("https://SECRET1.example/SECRET2/manifest.json").unwrap();
        let snippet =
            r#"{"manifest": {"id": "b"}, "responses": {"/meta/movie/tt1.json": "SECRET4"}}"#;
        let a = r.install(link, manifest("a")).unwrap().install_id;
        let snippet = parse_input(snippet).unwrap();
        let b = r.install(snippet, manifest("b")).unwrap().install_id;
        r.reorder(&[b.clone(), a.clone()]).unwrap();
        r.pin_meta(Some(&b)).unwrap();
        let patch = AddonPatch {
            enabled: Some(false),
            allow_probe: Some(false),
            share_playback: Some(true),
            ..AddonPatch::default()
        };
        r.update(&a, patch).unwrap();
    }

    fn file(addons: &[Value]) -> String {
        json!({"kind": KIND, "version": 1, "name": "Films", "filters": {}, "addons": addons})
            .to_string()
    }

    fn entry(id: &str) -> Value {
        json!({"id": id, "name": id, "choices": {},
            "link": format!("https://a.example/{id}/manifest.json"),
            "manifest": {"id": id, "name": id, "resources": ["stream"]}})
    }

    #[test]
    fn comes_back_the_same() {
        let (old, new) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let (old, new) = (open(&old), open(&new));
        full(&old);
        let text = export(&old, true);
        new.add_profile(read(&text).unwrap()).unwrap();
        assert_eq!(export(&new, true), text);
        assert_eq!(new.filters().unwrap(), old.filters().unwrap());
        let ids = |r: &Registry| -> Vec<String> {
            let list = r.list().unwrap();
            list.into_iter().map(|addon| addon.manifest.id).collect()
        };
        assert_eq!(ids(&new), ["b", "a"]);
        assert_eq!(
            new.pinned_meta().unwrap(),
            Some(new.list().unwrap()[0].install_id.clone())
        );
        assert!(!new.list().unwrap()[1].enabled);
        assert!(text.contains("SECRET1") || text.contains("secret1"));
    }

    #[test]
    fn without_links_nothing_private_is_written() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        full(&r);
        let text = export(&r, false);
        assert!(!text.to_lowercase().contains("secret"), "{text}");
        let profile = read(&text).unwrap();
        assert!(profile.addons.is_empty());
        let ids: Vec<_> = profile
            .missing
            .iter()
            .map(|m| m.addon_id.as_str())
            .collect();
        assert_eq!(ids, ["b", "a", "gone"]);
        assert!(profile.missing[0].choices.pinned && !profile.missing[1].choices.enabled);
    }

    #[test]
    fn one_bad_addon_becomes_missing() {
        let changed = |id: &str, part: &str, value: Value| {
            let mut entry = entry(id);
            entry[part] = value;
            entry
        };
        let needs_setup = json!({"id": "c", "name": "c", "resources": [],
            "behaviorHints": {"configurationRequired": true}});
        let text = file(&[
            entry("good"),
            changed("a", "link", json!("http://a.example/manifest.json")),
            changed("b", "link", json!("file:///C:/manifest.json")),
            changed("c", "manifest", needs_setup),
            changed("d", "manifest", json!("no")),
            entry("good"),
            changed(
                "e",
                "choices",
                json!({"timeoutMs": 60_000, "enabled": false}),
            ),
            changed("f", "choices", json!({"tier": "third"})),
            json!("no"),
            entry("last"),
        ]);
        let profile = read(&text).unwrap();
        let good: Vec<_> = profile
            .addons
            .iter()
            .map(|(_, m, _)| m.id.as_str())
            .collect();
        assert_eq!(good, ["good", "last"]);
        let missing: Vec<_> = profile
            .missing
            .iter()
            .map(|m| m.addon_id.as_str())
            .collect();
        assert_eq!(missing, ["a", "b", "c", "d", "good", "e", "f"]);
        let repaired = &profile.missing[5].choices;
        assert_eq!((repaired.timeout_ms, repaired.enabled), (3000, false));
        let dir = TempDir::new().unwrap();
        open(&dir).add_profile(profile).unwrap();
    }

    #[test]
    fn refuses_what_is_no_profile() {
        let many = file(&vec![entry("a"); 501]);
        let older = json!({"kind": KIND, "version": 0, "addons": []}).to_string();
        let manifest = manifest("a").to_value().to_string();
        for text in ["", "[]", "{}", "null", &many, &older, &manifest] {
            let short: String = text.chars().take(40).collect();
            assert_eq!(read(text), Err(ProfileFileError::NotAProfile), "{short}");
        }
        assert!(read(&file(&vec![entry("a"); 500])).is_ok());
        let newer = json!({"kind": KIND, "version": 2}).to_string();
        assert_eq!(read(&newer), Err(ProfileFileError::Newer));
        let mut large = file(&[]);
        large.push_str(&" ".repeat(LARGEST - large.len()));
        assert!(read(&large).is_ok());
        large.push(' ');
        assert_eq!(read(&large), Err(ProfileFileError::TooLarge));
        assert!(read(&format!("\u{feff}{}", file(&[]))).is_ok());
    }

    #[test]
    fn names_in_the_file_are_cleaned() {
        let named = |name: &str| {
            let text = json!({"kind": KIND, "version": 1, "name": name,
                "addons": [{"id": "a", "name": name}]});
            let profile = read(&text.to_string()).unwrap();
            (profile.name, profile.missing[0].name.clone())
        };
        let (profile, addon) = named(" Fi\nl\u{202e}ms ");
        assert_eq!((profile.as_str(), addon.as_str()), ("Films", "Films"));
        let (profile, addon) = named(&"ø".repeat(10_000));
        assert_eq!((profile.chars().count(), addon.chars().count()), (50, 200));
        let (profile, addon) = named("\u{1b}\u{202e} ");
        assert_eq!(
            (profile.as_str(), addon.as_str()),
            ("Imported profile", "Unnamed addon")
        );
    }

    #[test]
    fn only_one_addon_is_asked_first() {
        let pinned = |id: &str| {
            let mut entry = entry(id);
            entry["choices"] = json!({"pinned": true});
            entry
        };
        let profile = read(&file(&[pinned("a"), pinned("b")])).unwrap();
        let pins: Vec<_> = profile.addons.iter().map(|(.., c)| c.pinned).collect();
        assert_eq!(pins, [true, false]);
    }

    #[test]
    fn sharing_is_never_imported() {
        let mut sharing = entry("a");
        sharing["sharePlayback"] = json!(true);
        sharing["choices"] = json!({"sharePlayback": true, "shareLibrary": true});
        sharing["manifest"]["sharePlayback"] = json!(true);
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        r.add_profile(read(&file(&[sharing])).unwrap()).unwrap();
        let addon = &r.list().unwrap()[0];
        assert!(!addon.share_playback && !addon.share_library);
    }
}
