//! Lists of other addons that an addon can supply.

use std::{collections::HashSet, fmt};

use serde_json::Value;

use crate::{input::AddonUrl, json, manifest::Manifest};

const MOST: usize = 500;

/// An addon as the list describes it. Its own server has the last word.
#[derive(Clone, PartialEq)]
pub struct ListedAddon {
    pub address: AddonUrl,
    pub manifest: Manifest,
}

/// Leaves out what the list says, which can hold private links.
impl fmt::Debug for ListedAddon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ListedAddon({})", self.address)
    }
}

/// The entries that could be installed, each once.
pub fn parse(body: &Value) -> Vec<ListedAddon> {
    let mut seen = HashSet::new();
    let mut all = json::list(body, "addons", read).unwrap_or_default();
    all.retain(|addon| seen.insert(addon.address.expose().to_owned()));
    all.truncate(MOST);
    all
}

fn read(entry: &Value) -> Option<ListedAddon> {
    // Older ways to talk to an addon have other names.
    if !matches!(entry.get("transportName"), None | Some(Value::Null)) {
        let name = json::string(entry, "transportName")?;
        if name != "http" {
            return None;
        }
    }
    Some(ListedAddon {
        address: AddonUrl::parse(&json::string(entry, "transportUrl")?).ok()?,
        manifest: Manifest::from_value(entry.get("manifest")?).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn entry(address: &str) -> Value {
        json!({"transportName": "http", "transportUrl": address,
            "manifest": {"id": "a", "name": "A", "resources": ["stream"], "types": ["movie"]}})
    }

    fn with(address: &str, field: &str, value: Value) -> Value {
        let mut entry = entry(address);
        entry[field] = value;
        entry
    }

    #[test]
    fn keeps_only_entries_that_could_be_installed_and_each_once() {
        let good = "https://a.example/SECRET/manifest.json";
        let found = parse(&json!({"addons": [
            entry(good),
            with("https://b.example/manifest.json", "manifest", Value::Null),
            with("https://c.example/manifest.json", "manifest", json!({"id": "c"})),
            entry("file:///c:/x"),
            entry("http://public.example/manifest.json"),
            with("https://d.example/manifest.json", "transportName", json!("ipfs")),
            with("https://e.example/manifest.json", "transportUrl", json!(7)),
            "text",
            entry(good),
            entry("stremio://a.example/SECRET/manifest.json"),
        ]}));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].address.expose(), good);
        assert_eq!(found[0].manifest.name, "A");
        assert!(!format!("{found:?}").contains("SECRET"));
    }

    #[test]
    fn the_way_to_talk_to_it_may_be_left_out() {
        let mut entry = entry("https://a.example/manifest.json");
        entry.as_object_mut().unwrap().remove("transportName");
        assert_eq!(parse(&json!({"addons": [entry]})).len(), 1);
    }

    #[test]
    fn stops_at_500() {
        let all: Vec<_> = (0..501)
            .map(|n| entry(&format!("https://a.example/{n}/manifest.json")))
            .collect();
        assert_eq!(parse(&json!({"addons": all})).len(), 500);
        assert_eq!(parse(&json!({"addons": {}})).len(), 0);
        assert_eq!(parse(&json!([])).len(), 0);
    }
}
