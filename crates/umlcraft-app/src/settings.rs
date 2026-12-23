//! Small per-user settings, stored as JSON in `UmlCraft/settings.json` in the platform's folder
//! for them: `%APPDATA%` on Windows, `~/Library/Application Support` on macOS,
//! `$XDG_CONFIG_HOME` (else `~/.config`) elsewhere.

use std::fs;
use std::path::{Path, PathBuf};

use rust_i18n::t;
use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 8;

/// The sizes of the interface to choose from, in percent.
pub const SCALES: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

/// (code, native name) of every locale file, by code.
pub fn languages() -> Vec<(String, String)> {
    let mut codes = rust_i18n::available_locales!();
    codes.sort();
    codes
        .into_iter()
        .map(|code| {
            let name = t!("language.name", locale = &*code).into_owned();
            (code.into_owned(), name)
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Most recently used project files, newest first.
    pub recent: Vec<PathBuf>,
    /// `None` follows the system's language.
    pub language: Option<String>,
    /// `None` follows the system's appearance.
    pub dark: Option<bool>,
    /// The size of the interface in percent; `None` is 100. The diagrams have their own zoom.
    pub interface_scale: Option<u16>,
    /// Draw members' visibility in a column of its own, so all names of a compartment start
    /// in one line. Off by default: members then look as in Astah.
    pub visibility_column: bool,
    /// Mark abstract classes with the stereotype «abstract» above their name instead of UML's
    /// `{abstract}` below it.
    pub abstract_stereotype: bool,
    /// End read-only attributes in UML's `{readOnly}`. Off by default.
    pub read_only_constraint: bool,
    /// Write stereotypes and keywords in guillemets, `«include»`, as UML does. Off by default:
    /// `<<include>>`, as in Astah.
    pub guillemets: bool,
    /// Moved nodes line up with the others when they come close; `None` is on.
    pub align_to_nodes: Option<bool>,
    /// The language of new structograms' keywords, a code of `umlcraft_nsd::Keywords` (`de`,
    /// `en`); `None` follows the user interface.
    pub structogram_keywords: Option<String>,
    /// The ribbon shows only its tabs.
    pub ribbon_collapsed: bool,
    /// The model tree left of the diagram, or the properties right of it, are hidden.
    pub model_tree_hidden: bool,
    pub properties_hidden: bool,
    /// Whether UmlCraft may ask GitHub for new versions; `None` until the user answered.
    pub update_check: Option<bool>,
    /// When it last asked, in seconds since the Unix epoch.
    pub last_update_check: Option<u64>,
    /// The latest release it found, e.g. `0.15.3`.
    pub latest_version: Option<String>,
    /// The settings as this program last read or wrote them: saving writes only what it
    /// changed since, so that a second UmlCraft running keeps its changes.
    #[serde(skip)]
    base: Option<serde_json::Value>,
}

impl Settings {
    /// Where they are stored; a headless MCP session reads how diagrams are drawn from there.
    fn file() -> Option<PathBuf> {
        umlcraft_mcp::host::settings_file()
    }

    /// Loads the settings; a missing or broken file gives the defaults.
    pub fn load() -> Self {
        let mut settings = Self::file()
            .and_then(|f| fs::read_to_string(f).ok())
            .map_or_else(Self::default, |json| Self::from_json(&json));
        settings.base = serde_json::to_value(&settings).ok();
        settings
    }

    /// Reads each setting on its own, so one that is wrong (`"dark": "yes"`) falls back to its
    /// default without taking the others, the recent files above all, along.
    fn from_json(json: &str) -> Self {
        let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(json) else {
            return Self::default();
        };
        fn field<T: serde::de::DeserializeOwned + Default>(
            fields: &serde_json::Map<String, serde_json::Value>,
            name: &str,
        ) -> T {
            fields
                .get(name)
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default()
        }
        let recent = match fields.get("recent") {
            Some(serde_json::Value::Array(paths)) => {
                paths.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()
            }
            _ => Vec::new(),
        };
        Self {
            recent,
            language: field(&fields, "language"),
            dark: field(&fields, "dark"),
            interface_scale: field(&fields, "interfaceScale"),
            visibility_column: field(&fields, "visibilityColumn"),
            abstract_stereotype: field(&fields, "abstractStereotype"),
            read_only_constraint: field(&fields, "readOnlyConstraint"),
            guillemets: field(&fields, "guillemets"),
            align_to_nodes: field(&fields, "alignToNodes"),
            structogram_keywords: field(&fields, "structogramKeywords"),
            ribbon_collapsed: field(&fields, "ribbonCollapsed"),
            model_tree_hidden: field(&fields, "modelTreeHidden"),
            properties_hidden: field(&fields, "propertiesHidden"),
            update_check: field(&fields, "updateCheck"),
            last_update_check: field(&fields, "lastUpdateCheck"),
            latest_version: field(&fields, "latestVersion"),
            base: None,
        }
    }

    /// Best effort: a failure to write settings must never disturb the user's work. Written
    /// to a file beside and renamed, so a crash never leaves half a file.
    pub fn save(&mut self) {
        let Some(file) = Self::file() else { return };
        let Ok(mine) = serde_json::to_value(&*self) else { return };
        let on_disk = fs::read_to_string(&file).ok().and_then(|j| serde_json::from_str(&j).ok());
        let merged = merged(self.base.as_ref(), &mine, on_disk);
        if let Some(dir) = file.parent()
            && fs::create_dir_all(dir).is_ok()
            && let Ok(json) = serde_json::to_string_pretty(&merged)
        {
            let _ = umlcraft_mcp::host::write_replacing(&file, json.as_bytes());
        }
        self.base = Some(mine);
    }

    /// Adds `path` to the recent files as saved now, so that another UmlCraft window's recent
    /// files are kept, and saves them.
    pub fn remember(&mut self, path: &Path) {
        if let Some(file) = Self::file()
            && let Ok(json) = fs::read_to_string(file)
        {
            let saved = Self::from_json(&json).recent;
            if !saved.is_empty() {
                self.recent = saved;
            }
        }
        self.add_recent(path);
        self.save();
    }

    /// The size of the interface in percent. A size written into the file by hand counts as
    /// long as the window stays usable with it.
    pub fn scale(&self) -> u16 {
        self.interface_scale.unwrap_or(100).clamp(50, 300)
    }

    /// How diagrams are drawn, as far as the settings decide it.
    pub fn display(&self) -> crate::canvas::Display {
        crate::canvas::Display {
            visibility_column: self.visibility_column,
            abstract_stereotype: self.abstract_stereotype,
            read_only_constraint: self.read_only_constraint,
            guillemets: self.guillemets,
        }
    }

    /// Takes how diagrams are drawn from `display`.
    pub fn set_display(&mut self, display: crate::canvas::Display) {
        self.visibility_column = display.visibility_column;
        self.abstract_stereotype = display.abstract_stereotype;
        self.read_only_constraint = display.read_only_constraint;
        self.guillemets = display.guillemets;
    }

    /// Whether moved nodes line up with the others; on unless switched off.
    pub fn aligns_to_nodes(&self) -> bool {
        self.align_to_nodes != Some(false)
    }

    /// The keywords new structograms are written with: those of the chosen language, else of
    /// the user interface; English for a language without keywords.
    pub fn keywords(&self) -> umlcraft_nsd::Keywords {
        let language = self.structogram_keywords.clone().unwrap_or_else(|| self.ui_language());
        umlcraft_nsd::Keywords::by_code(&language).unwrap_or_default()
    }

    /// The language to show: the chosen one, else the system's.
    pub fn ui_language(&self) -> String {
        self.language.clone().unwrap_or_else(system_language)
    }

    /// Whether to ask GitHub for new versions now (`now` in seconds since the Unix epoch): if
    /// the user agreed and the last check is a day ago.
    pub fn update_due(&self, now: u64) -> bool {
        let interval = crate::update::INTERVAL.as_secs();
        self.update_check == Some(true)
            && self.last_update_check.is_none_or(|last| now >= last.saturating_add(interval))
    }

    /// The release found last, if it is newer than the version running.
    pub fn available_update(&self) -> Option<String> {
        let latest = self.latest_version.as_deref()?;
        crate::update::newer(latest, &crate::update::current_version()).map(|v| v.to_string())
    }

    pub fn add_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
    }

    /// Takes `path` off the recent files, e.g. once it no longer opens. Whether it was there.
    pub fn remove_recent(&mut self, path: &Path) -> bool {
        let before = self.recent.len();
        self.recent.retain(|p| p != path);
        self.recent.len() != before
    }
}

/// The settings to write: those on disk (another UmlCraft may have changed them since `base`
/// was read), with what this program changed since then (`mine` where it differs from
/// `base`). Without a base or a readable file, `mine` as it is.
fn merged(
    base: Option<&serde_json::Value>,
    mine: &serde_json::Value,
    on_disk: Option<serde_json::Value>,
) -> serde_json::Value {
    use serde_json::Value;
    let (Some(Value::Object(base)), Value::Object(mine), Some(Value::Object(mut disk))) =
        (base, mine, on_disk)
    else {
        return mine.clone();
    };
    for (key, value) in mine {
        if base.get(key) != Some(value) {
            disk.insert(key.clone(), value.clone());
        }
    }
    Value::Object(disk)
}

/// The system's language if UmlCraft speaks it, else English.
fn system_language() -> String {
    language_of(&sys_locale::get_locale().unwrap_or_default())
}

/// The language of the user interface for a locale such as `de-AT`: the one its code starts
/// with, else English.
fn language_of(locale: &str) -> String {
    languages()
        .into_iter()
        .map(|(code, _)| code)
        .find(|code| locale.starts_with(code.as_str()))
        .unwrap_or_else(|| "en".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_are_unique_newest_first_and_bounded() {
        let mut s = Settings::default();
        for i in 0..10 {
            s.add_recent(Path::new(&format!("p{i}.ucraft")));
        }
        s.add_recent(Path::new("p5.ucraft"));
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], Path::new("p5.ucraft"));
        assert_eq!(s.recent.iter().filter(|p| *p == Path::new("p5.ucraft")).count(), 1);
    }

    #[test]
    fn saving_keeps_what_another_window_changed() {
        let base = serde_json::json!({ "dark": null, "updateCheck": null, "recent": [] });
        // This window opened a file; the other one meanwhile chose the dark theme.
        let mine = serde_json::json!({ "dark": null, "updateCheck": null, "recent": ["a"] });
        let disk = serde_json::json!({ "dark": true, "updateCheck": null, "recent": [] });
        let written = merged(Some(&base), &mine, Some(disk));
        assert_eq!(written["dark"], true);
        assert_eq!(written["recent"], serde_json::json!(["a"]));
        // Without a file, or never read, it writes its own.
        assert_eq!(merged(Some(&base), &mine, None), mine);
        assert_eq!(merged(None, &mine, Some(serde_json::json!({ "dark": true }))), mine);
    }

    #[test]
    fn a_wrong_setting_keeps_the_others() {
        let s = Settings::from_json(
            r#"{"recent": ["a.ucraft", 3, "b.ucraft"], "dark": "yes", "language": "de", "visibilityColumn": true}"#,
        );
        assert_eq!(s.recent, [Path::new("a.ucraft"), Path::new("b.ucraft")]);
        assert_eq!((s.dark, s.language.as_deref(), s.visibility_column), (None, Some("de"), true));
        assert_eq!(Settings::from_json("not json"), Settings::default());
        let round = Settings::from_json(&serde_json::to_string(&s).unwrap());
        assert_eq!(round, s);
    }

    #[test]
    fn the_interface_scale_is_100_percent_unless_chosen_and_stays_usable() {
        assert_eq!(Settings::default().scale(), 100);
        assert!(SCALES.contains(&100));
        for (json, percent) in [
            (r#"{"interfaceScale": 125}"#, 125),
            (r#"{"interfaceScale": 5}"#, 50),
            (r#"{"interfaceScale": 1000}"#, 300),
            (r#"{"interfaceScale": "big"}"#, 100),
        ] {
            assert_eq!(Settings::from_json(json).scale(), percent, "{json}");
        }
    }

    #[test]
    fn structogram_keywords_follow_the_interface_unless_chosen() {
        use umlcraft_nsd::Keywords;
        let mut s = Settings { language: Some("de".into()), ..Settings::default() };
        assert_eq!(s.keywords(), Keywords::by_code("de").unwrap());
        s.structogram_keywords = Some("en".into());
        assert_eq!(s.keywords(), Keywords::english());
        s.language = Some("en".into());
        s.structogram_keywords = None;
        assert_eq!(s.keywords(), Keywords::english());
        let s = Settings::from_json(r#"{"language": "en", "structogramKeywords": "de"}"#);
        assert_eq!(s.keywords(), Keywords::by_code("de").unwrap());
    }

    #[test]
    fn updates_are_checked_once_a_day_and_only_when_agreed() {
        let day = crate::update::INTERVAL.as_secs();
        let s = Settings::from_json(r#"{"updateCheck": true, "lastUpdateCheck": 1000}"#);
        assert!(!s.update_due(1000 + day - 1));
        assert!(s.update_due(1000 + day));
        assert!(Settings { update_check: Some(true), ..Settings::default() }.update_due(5));
        assert!(!Settings { update_check: Some(false), ..Settings::default() }.update_due(5));
        assert!(!Settings::default().update_due(5));
        let found = |v: &str| Settings { latest_version: Some(v.into()), ..Settings::default() };
        assert_eq!(found("999.0.0").available_update().as_deref(), Some("999.0.0"));
        assert_eq!(found("0.1.0").available_update(), None);
        assert_eq!(Settings::default().available_update(), None);
    }

    #[test]
    fn system_locales_map_to_a_known_language() {
        assert_eq!(language_of("de-AT"), "de");
        assert_eq!(language_of("de"), "de");
        assert_eq!(language_of("en-US"), "en");
        assert_eq!(language_of("fr-FR"), "fr");
        assert_eq!(language_of("fr-CA"), "fr");
        assert_eq!(language_of("xx-YY"), "en");
        assert_eq!(language_of(""), "en");
    }

    #[test]
    fn languages_come_from_the_locale_files() {
        let all = languages();
        assert!(all.is_sorted_by(|a, b| a.0 <= b.0));
        assert!(all.contains(&("de".into(), "Deutsch".into())));
        assert!(all.contains(&("en".into(), "English".into())));
        assert!(all.contains(&("fr".into(), "Français".into())));
    }
}
