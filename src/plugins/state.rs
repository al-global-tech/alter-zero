//! `plugins.json` — the added marketplaces and the installed plugins
//! (`docs/plugins.md` *Installed plugins on disk*).
//!
//! One file per user. Every write is a read-modify-write over the file **as
//! it is on disk now** ([`update_file`]), the `trust.json` posture: two
//! sessions changing plugins at once each keep the other's change, and a
//! file that will not parse is never written over — a typo must not be
//! "fixed" by replacing the user's plugins with an empty list.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::id::PluginId;
use super::source::MarketplaceSource;

/// An added marketplace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketplaceRecord {
    /// Where it came from — what an update fetches again.
    pub source: MarketplaceSource,
    /// Its root on this machine: the clone, or the folder itself.
    pub root: PathBuf,
}

/// An installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledRecord {
    /// Whether its components load. Installing sets it.
    pub enabled: bool,
    /// The version it was installed at, when it says one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Its root: the installed copy, or — for a local marketplace's own
    /// plugin — its folder, loaded in place.
    pub root: PathBuf,
    /// The marketplace entry standing in for the manifest of a plugin that
    /// ships none (Claude Code's `strict: false`), as JSON — kept so that
    /// loading the plugin never re-reads a catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// The whole file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginsFile {
    #[serde(default)]
    pub marketplaces: BTreeMap<String, MarketplaceRecord>,
    /// Keyed by the `name@marketplace` id.
    #[serde(default)]
    pub plugins: BTreeMap<String, InstalledRecord>,
}

impl PluginsFile {
    /// Parse the file. Empty (or whitespace) is an empty file — `: >
    /// plugins.json` is how a user resets it by hand.
    ///
    /// # Errors
    /// The parse error, so the caller can say which file is broken and
    /// keep plugins off rather than guess.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// The file's text, pretty-printed with a closing newline.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        text.push('\n');
        text
    }

    /// The installed plugins, ids parsed; a key that is not a valid id is
    /// skipped (a hand edit gone wrong costs only itself).
    #[must_use]
    pub fn installed(&self) -> Vec<(PluginId, &InstalledRecord)> {
        self.plugins
            .iter()
            .filter_map(|(key, record)| PluginId::parse(key).ok().map(|id| (id, record)))
            .collect()
    }

    /// The installed record of `id`.
    #[must_use]
    pub fn plugin(&self, id: &PluginId) -> Option<&InstalledRecord> {
        self.plugins.get(&id.key())
    }

    /// Turn `id` on or off; `false` when it is not installed.
    pub fn set_enabled(&mut self, id: &PluginId, enabled: bool) -> bool {
        match self.plugins.get_mut(&id.key()) {
            Some(record) => {
                record.enabled = enabled;
                true
            }
            None => false,
        }
    }

    /// The ids installed from `marketplace`, in id order.
    #[must_use]
    pub fn plugins_of(&self, marketplace: &str) -> Vec<PluginId> {
        self.installed()
            .into_iter()
            .filter(|(id, _)| id.marketplace == marketplace)
            .map(|(id, _)| id)
            .collect()
    }

    /// The marketplace whose source is `source`, if one is added.
    #[must_use]
    pub fn marketplace_with_source(&self, source: &MarketplaceSource) -> Option<&str> {
        self.marketplaces
            .iter()
            .find(|(_, record)| &record.source == source)
            .map(|(name, _)| name.as_str())
    }
}

/// Apply `change` to the file whose current text is `existing` and return
/// the text to write.
///
/// # Errors
/// The existing file does not parse — nothing is written over it.
pub fn update_file(
    existing: &str,
    change: impl FnOnce(&mut PluginsFile),
) -> Result<String, String> {
    let mut file = PluginsFile::parse(existing)?;
    change(&mut file);
    Ok(file.to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(root: &str) -> InstalledRecord {
        InstalledRecord {
            enabled: true,
            version: Some("1.0.0".to_string()),
            root: PathBuf::from(root),
            entry: None,
        }
    }

    #[test]
    fn the_file_round_trips() {
        let mut file = PluginsFile::default();
        file.marketplaces.insert(
            "acme".to_string(),
            MarketplaceRecord {
                source: MarketplaceSource::Git {
                    url: "https://github.com/acme/tools.git".to_string(),
                    reference: None,
                },
                root: PathBuf::from("/cfg/plugins/marketplaces/acme"),
            },
        );
        file.plugins.insert(
            "lint@acme".to_string(),
            record("/cfg/plugins/cache/acme/lint"),
        );
        let back = PluginsFile::parse(&file.to_json()).expect("parse");
        assert_eq!(back, file);
        assert!(file.to_json().ends_with('\n'));
    }

    #[test]
    fn an_empty_file_is_empty_and_a_broken_one_is_an_error() {
        assert_eq!(PluginsFile::parse("  \n"), Ok(PluginsFile::default()));
        assert!(PluginsFile::parse("{ not json").is_err());
    }

    #[test]
    fn a_write_never_replaces_a_file_that_does_not_parse() {
        assert!(update_file("{ broken", |file| file.plugins.clear()).is_err());
        let written = update_file("", |file| {
            file.plugins.insert("a@m".to_string(), record("/r"));
        })
        .expect("written");
        assert!(written.contains("\"a@m\""));
    }

    #[test]
    fn a_write_keeps_what_another_session_added() {
        let theirs = update_file("", |file| {
            file.plugins.insert("theirs@m".to_string(), record("/t"));
        })
        .expect("theirs");
        let ours = update_file(&theirs, |file| {
            file.plugins.insert("ours@m".to_string(), record("/o"));
        })
        .expect("ours");
        let file = PluginsFile::parse(&ours).expect("parse");
        assert_eq!(file.plugins.len(), 2);
    }

    #[test]
    fn enabling_and_listing_by_marketplace() {
        let mut file = PluginsFile::default();
        file.plugins.insert("lint@acme".to_string(), record("/l"));
        file.plugins.insert("fmt@acme".to_string(), record("/f"));
        file.plugins.insert("other@zed".to_string(), record("/o"));
        file.plugins.insert("not an id".to_string(), record("/x"));
        let lint = PluginId::new("lint", "acme");
        assert!(file.set_enabled(&lint, false));
        assert!(!file.plugin(&lint).expect("installed").enabled);
        assert!(!file.set_enabled(&PluginId::new("ghost", "acme"), true));
        assert_eq!(
            file.plugins_of("acme"),
            [PluginId::new("fmt", "acme"), PluginId::new("lint", "acme")]
        );
        assert_eq!(file.installed().len(), 3, "the bad key is skipped");
    }

    #[test]
    fn a_marketplace_is_found_by_its_source() {
        let mut file = PluginsFile::default();
        let source = MarketplaceSource::Directory {
            path: PathBuf::from("/m"),
        };
        file.marketplaces.insert(
            "local".to_string(),
            MarketplaceRecord {
                source: source.clone(),
                root: PathBuf::from("/m"),
            },
        );
        assert_eq!(file.marketplace_with_source(&source), Some("local"));
        assert_eq!(
            file.marketplace_with_source(&MarketplaceSource::Directory {
                path: PathBuf::from("/x")
            }),
            None
        );
    }
}
