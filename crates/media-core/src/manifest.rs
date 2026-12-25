//! Addon manifests: what an addon offers and which requests it should receive.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::json;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("The address did not return JSON.")]
    NotJson,
    #[error("That is not an addon manifest: {0}.")]
    NotAManifest(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub logo: Option<String>,
    pub types: Vec<String>,
    pub id_prefixes: Option<Vec<String>>,
    pub resources: Vec<Resource>,
    pub catalogs: Vec<Catalog>,
    pub addon_catalogs: Vec<Catalog>,
    pub behavior_hints: ManifestHints,
}

/// Absent `types` means the manifest's own; absent `id_prefixes` means every ID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resource {
    pub name: String,
    pub types: Option<Vec<String>>,
    pub id_prefixes: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub extra: Vec<Extra>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extra {
    pub name: String,
    pub is_required: bool,
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ManifestHints {
    pub adult: bool,
    pub p2p: bool,
    pub configurable: bool,
    pub configuration_required: bool,
}

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Manifest, ManifestError> {
        let value: Value = serde_json::from_slice(bytes).map_err(|_| ManifestError::NotJson)?;
        Manifest::from_value(&value)
    }

    pub fn from_value(value: &Value) -> Result<Manifest, ManifestError> {
        let missing = |field: &str| ManifestError::NotAManifest(format!("it has no {field}"));
        let id_prefixes = read_prefixes(value);
        let resources = json::list(value, "resources", |item| read_resource(item, &id_prefixes))
            .ok_or_else(|| missing("resources"))?;
        let hints = &value["behaviorHints"];
        Ok(Manifest {
            id: json::string(value, "id").ok_or_else(|| missing("id"))?,
            name: json::string(value, "name").ok_or_else(|| missing("name"))?,
            version: json::string(value, "version").unwrap_or_default(),
            description: json::string(value, "description").unwrap_or_default(),
            logo: json::string(value, "logo"),
            types: json::strings(value, "types").unwrap_or_default(),
            id_prefixes,
            resources,
            catalogs: json::list(value, "catalogs", read_catalog).unwrap_or_default(),
            addon_catalogs: json::list(value, "addonCatalogs", read_catalog).unwrap_or_default(),
            behavior_hints: ManifestHints {
                adult: json::flag(hints, "adult"),
                p2p: json::flag(hints, "p2p"),
                configurable: json::flag(hints, "configurable"),
                configuration_required: json::flag(hints, "configurationRequired"),
            },
        })
    }

    /// The manifest as an addon would send it, for [`Manifest::from_value`].
    pub fn to_value(&self) -> Value {
        let catalogs = |list: &[Catalog]| -> Vec<Value> {
            let extra = |extra: &Extra| {
                json!({"name": extra.name, "isRequired": extra.is_required,
                    "options": extra.options})
            };
            let write = |catalog: &Catalog| {
                json!({"type": catalog.kind, "id": catalog.id, "name": catalog.name,
                    "extra": catalog.extra.iter().map(extra).collect::<Vec<_>>()})
            };
            list.iter().map(write).collect()
        };
        let resource = |resource: &Resource| {
            json!({"name": resource.name, "types": resource.types,
                "idPrefixes": resource.id_prefixes})
        };
        let hints = &self.behavior_hints;
        json!({
            "id": self.id,
            "name": self.name,
            "version": self.version,
            "description": self.description,
            "logo": self.logo,
            "types": self.types,
            "idPrefixes": self.id_prefixes,
            "resources": self.resources.iter().map(resource).collect::<Vec<_>>(),
            "catalogs": catalogs(&self.catalogs),
            "addonCatalogs": catalogs(&self.addon_catalogs),
            "behaviorHints": {
                "adult": hints.adult,
                "p2p": hints.p2p,
                "configurable": hints.configurable,
                "configurationRequired": hints.configuration_required,
            },
        })
    }

    /// Whether the protocol says this addon should receive the request. Catalogs are
    /// not matched this way: they are always requested when listed.
    pub fn handles(&self, resource: &str, kind: &str, id: &str) -> bool {
        self.resources.iter().any(|r| {
            r.name == resource
                && r.types
                    .as_ref()
                    .unwrap_or(&self.types)
                    .iter()
                    .any(|t| t == kind)
                && r.id_prefixes
                    .as_ref()
                    .is_none_or(|prefixes| prefixes.iter().any(|p| id.starts_with(p.as_str())))
        })
    }
}

impl Catalog {
    /// The genres to choose from. Empty when there is no such choice.
    pub fn genres(&self) -> &[String] {
        self.extra("genre").map_or(&[], |extra| &extra.options)
    }

    pub fn needs_genre(&self) -> bool {
        self.extra("genre").is_some_and(|extra| extra.is_required)
    }

    /// Whether it can be read page by page.
    pub fn can_skip(&self) -> bool {
        self.extra("skip").is_some()
    }

    /// Whether it can be listed with nothing but a choice of genre.
    pub fn can_browse(&self) -> bool {
        let known = |extra: &Extra| extra.name == "genre" && !extra.options.is_empty();
        self.extra.iter().all(|e| !e.is_required || known(e))
    }

    /// Whether it can be shown without asking the user for anything.
    pub fn needs_nothing(&self) -> bool {
        self.extra.iter().all(|extra| !extra.is_required)
    }

    /// Whether it needs nothing beyond search text.
    pub fn can_search(&self) -> bool {
        self.extra("search").is_some()
            && self
                .extra
                .iter()
                .all(|extra| !extra.is_required || extra.name == "search")
    }

    fn extra(&self, name: &str) -> Option<&Extra> {
        self.extra.iter().find(|extra| extra.name == name)
    }
}

/// An empty list restricts nothing; otherwise the addon could never be asked.
fn read_prefixes(value: &Value) -> Option<Vec<String>> {
    json::strings(value, "idPrefixes").filter(|prefixes| !prefixes.is_empty())
}

fn read_resource(item: &Value, manifest_prefixes: &Option<Vec<String>>) -> Option<Resource> {
    if let Some(name) = item.as_str() {
        return Some(Resource {
            name: name.to_owned(),
            types: None,
            id_prefixes: manifest_prefixes.clone(),
        });
    }
    Some(Resource {
        name: json::string(item, "name")?,
        types: json::strings(item, "types"),
        id_prefixes: read_prefixes(item),
    })
}

fn read_catalog(item: &Value) -> Option<Catalog> {
    let id = json::string(item, "id")?;
    Some(Catalog {
        kind: json::string(item, "type")?,
        name: json::string(item, "name").unwrap_or_else(|| id.clone()),
        extra: json::list(item, "extra", |extra| {
            Some(Extra {
                name: json::string(extra, "name")?,
                is_required: json::flag(extra, "isRequired"),
                options: json::strings(extra, "options").unwrap_or_default(),
            })
        })
        .unwrap_or_else(|| read_older_extra(item)),
        id,
    })
}

/// Older addons list names only, in two fields.
fn read_older_extra(item: &Value) -> Vec<Extra> {
    let required = json::strings(item, "extraRequired").unwrap_or_default();
    let mut names = json::strings(item, "extraSupported").unwrap_or_default();
    for name in &required {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
        .into_iter()
        .map(|name| Extra {
            is_required: required.contains(&name),
            name,
            options: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn parse(value: Value) -> Result<Manifest, ManifestError> {
        Manifest::parse(value.to_string().as_bytes())
    }

    #[test]
    fn written_and_read_again_it_is_the_same() {
        for value in [
            json!({"id": "a", "name": "A", "resources": ["stream"]}),
            json!({"id": "a", "name": "A", "version": "1.2.3", "description": "Text",
                "logo": "https://a.example/logo.png", "types": ["movie"], "idPrefixes": ["tt"],
                "resources": ["meta", {"name": "stream", "types": ["series"]},
                    {"name": "subtitles", "idPrefixes": ["kitsu:"]}],
                "catalogs": [
                    {"type": "movie", "id": "top", "extraSupported": ["skip"]},
                    {"type": "movie", "id": "all", "name": "All",
                        "extra": [{"name": "genre", "isRequired": true, "options": ["Drama"]}]}],
                "addonCatalogs": [{"type": "all", "id": "more"}],
                "behaviorHints": {"adult": true, "p2p": true, "configurable": true}}),
        ] {
            let manifest = parse(value).unwrap();
            assert_eq!(Manifest::from_value(&manifest.to_value()), Ok(manifest));
        }
    }

    fn manifest(extra: Value) -> Manifest {
        let mut base = json!({
            "id": "org.test", "name": "Test", "version": "1.0.0", "description": "d",
            "types": ["movie"], "resources": ["stream"], "catalogs": []
        });
        for (key, value) in extra.as_object().unwrap() {
            base[key] = value.clone();
        }
        parse(base).unwrap()
    }

    #[test]
    fn string_resource_uses_manifest_rules() {
        let m = manifest(json!({"idPrefixes": ["tt"]}));
        assert!(m.handles("stream", "movie", "tt1"));
        assert!(!m.handles("stream", "series", "tt1"));
        assert!(!m.handles("stream", "movie", "kitsu:1"));
        assert!(!m.handles("meta", "movie", "tt1"));
    }

    #[test]
    fn object_resource_overrides_manifest_rules() {
        let m = manifest(json!({
            "idPrefixes": ["tt"],
            "resources": [{"name": "stream", "types": ["series"], "idPrefixes": ["kitsu:"]}]
        }));
        assert!(m.handles("stream", "series", "kitsu:1"));
        assert!(!m.handles("stream", "movie", "tt1"));
        assert!(!m.handles("stream", "series", "tt1"));
    }

    #[test]
    fn object_without_prefixes_matches_every_id() {
        let m = manifest(json!({
            "idPrefixes": ["tt"],
            "resources": [{"name": "stream", "types": ["movie"]}, {"name": "meta"}]
        }));
        assert!(m.handles("stream", "movie", "anything"));
        assert!(m.handles("meta", "movie", "anything"));
        assert!(!m.handles("meta", "series", "anything"));
    }

    #[test]
    fn empty_prefix_list_matches_every_id() {
        let m = manifest(json!({"idPrefixes": []}));
        assert!(m.handles("stream", "movie", "anything"));
    }

    #[test]
    fn search_only_catalog_is_not_on_home() {
        let m = manifest(json!({"catalogs": [
            {"type": "movie", "id": "top", "name": "Top", "extra": [{"name": "search"}, {"name": "skip"}]},
            {"type": "movie", "id": "find", "name": "Find", "extra": [{"name": "search", "isRequired": true}]},
            {"type": "movie", "id": "genre", "extra": [{"name": "genre", "isRequired": true, "options": ["Drama"]}, {"name": "search"}]}
        ]}));
        let ids = |wanted: fn(&Catalog) -> bool| -> Vec<&str> {
            let list = m.catalogs.iter().filter(|c| wanted(c));
            list.map(|c| c.id.as_str()).collect()
        };
        assert_eq!(ids(Catalog::needs_nothing), ["top"]);
        assert_eq!(ids(Catalog::can_search), ["top", "find"]);
        assert_eq!(m.catalogs[2].extra[0].options, ["Drama"]);
        assert_eq!(m.catalogs[2].name, "genre", "falls back to the id");
    }

    #[test]
    fn missing_id_name_or_resources_is_rejected() {
        for field in ["id", "name", "resources"] {
            let mut value = json!({"id": "a", "name": "A", "types": [], "resources": ["meta"]});
            value.as_object_mut().unwrap().remove(field);
            match parse(value) {
                Err(ManifestError::NotAManifest(why)) => assert!(why.contains(field), "{why}"),
                other => panic!("{field}: {other:?}"),
            }
        }
        assert_eq!(
            Manifest::parse(b"<html>").unwrap_err(),
            ManifestError::NotJson
        );
        assert!(matches!(
            parse(json!([])),
            Err(ManifestError::NotAManifest(_))
        ));
    }

    #[test]
    fn optional_fields_may_be_missing_null_or_unknown() {
        let m = parse(json!({
            "id": "a", "name": "A", "types": ["movie"], "resources": ["meta", 7, {"types": []}],
            "logo": null, "idPrefixes": null, "behaviorHints": null, "somethingNew": {"x": 1}
        }))
        .unwrap();
        assert_eq!((m.version.as_str(), m.description.as_str()), ("", ""));
        assert!(m.catalogs.is_empty() && m.logo.is_none());
        assert_eq!(m.resources.len(), 1, "unusable resources are skipped");
        assert!(m.handles("meta", "movie", "anything"));
        assert!(!m.behavior_hints.configuration_required);
    }

    #[test]
    fn reads_hints() {
        let m = manifest(json!({"behaviorHints": {
            "adult": true, "p2p": true, "configurable": true, "configurationRequired": true
        }}));
        let hints = m.behavior_hints;
        assert!(hints.adult && hints.p2p && hints.configurable && hints.configuration_required);
    }

    #[test]
    fn reads_older_catalog_fields() {
        let m = manifest(json!({"catalogs": [
            {"type": "movie", "id": "find", "extraSupported": ["search", "skip"], "extraRequired": ["search"]},
            {"type": "movie", "id": "top", "extraSupported": ["skip"]}
        ]}));
        let ids = |wanted: fn(&Catalog) -> bool| -> Vec<&str> {
            let list = m.catalogs.iter().filter(|c| wanted(c));
            list.map(|c| c.id.as_str()).collect()
        };
        assert_eq!(ids(Catalog::needs_nothing), ["top"]);
        assert_eq!(ids(Catalog::can_search), ["find"]);
    }
}
