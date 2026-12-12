//! What the tools work on ([`Host`]): the project open in the app, or a [`Headless`] one; and
//! which folders they may read and write files in ([`Access`]).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use umlcraft_model::{DiagramKind, Document, Id, Model};
use umlcraft_notation::arial::ArialMeasure;
use umlcraft_notation::edit;
use umlcraft_notation::scene::{Display, Displayed, TextMeasure};

/// The project the tools read and edit, and what the user is looking at.
pub trait Host {
    fn document(&self) -> &Document;
    /// The document to edit, with the measure that sizes its boxes.
    fn parts(&mut self) -> (&mut Document, &dyn TextMeasure);
    /// The undo label of a change made by `tool`.
    fn label(&self, tool: &str) -> String;
    /// The file the project was opened from or last saved to.
    fn path(&self) -> Option<&Path>;
    /// Whether this is the project open in the app, which the user sees change.
    fn live(&self) -> bool;
    /// The diagram shown, or last worked on.
    fn active_diagram(&self) -> Option<Id>;
    /// Selected presentations of the active diagram.
    fn selection(&self) -> Vec<Id>;
    /// Shows `diagram` (in the app: brings its tab to the front).
    fn show_diagram(&mut self, diagram: Id);
    /// Replaces the project, e.g. with one opened from a file; `Err` with the reason when it
    /// may not (the app keeps a project with unsaved changes).
    fn replace(&mut self, doc: Document, path: Option<PathBuf>) -> Result<(), String>;
    /// Notes that the project was saved to `path`.
    fn saved(&mut self, path: PathBuf);
    /// Selects `presentations` of the active diagram (none: clears the selection).
    fn select(&mut self, presentations: Vec<Id>);
    /// Selects in `structogram`, which is shown: an element, the structogram as a whole or
    /// nothing. Only the app's editor has a selection in a structogram.
    fn select_in_structogram(&mut self, _structogram: Id, _selection: umlcraft_nsd::Selection) {}
    /// How diagrams are drawn beyond what they store.
    fn display(&mut self) -> Display {
        self.parts().1.display()
    }
    /// Draws diagrams as `display` says from now on: in the app, as if the user changed its
    /// settings.
    fn set_display(&mut self, display: Display);
}

/// The path in the environment variable `name`, unless it is missing or empty.
pub fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The platform's folder for the settings of applications: `%APPDATA%` on Windows,
/// `~/Library/Application Support` on macOS, `$XDG_CONFIG_HOME` (else `~/.config`) elsewhere.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_path("APPDATA")
    } else if cfg!(target_os = "macos") {
        env_path("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|h| h.join(".config")))
    }
}

/// The app's settings file, `UmlCraft/settings.json` in the [`config_dir`].
pub fn settings_file() -> Option<PathBuf> {
    Some(config_dir()?.join("UmlCraft").join("settings.json"))
}

/// Writes `bytes` to a file beside `path` that then takes its place, so that `path` is never
/// left half written and a hard link to a file elsewhere is replaced rather than written
/// through.
pub fn write_replacing(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".umlcraft-tmp");
    let tmp = PathBuf::from(tmp);
    let written = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(())
}

/// How the app draws diagrams, from its settings file, so that a headless session draws them
/// the same; all off without the file.
pub fn app_display() -> Display {
    let settings: Value = settings_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let on = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(false);
    Display {
        visibility_column: on("visibilityColumn"),
        abstract_stereotype: on("abstractStereotype"),
        read_only_constraint: on("readOnlyConstraint"),
        guillemets: on("guillemets"),
    }
}

/// Folders in which tools may open, save and export files: the read and write roots of the
/// Craft apps' RFC-0015. A write folder may be read too; a read folder that is not also a write
/// folder may only be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// Folders whose files may only be read (`--automation-read-root`).
    pub read: Vec<PathBuf>,
    /// Folders whose files may be read and written (`--automation-write-root`,
    /// `--allow-path`).
    pub write: Vec<PathBuf>,
    /// Any folder (`--allow-any-path`).
    pub any: bool,
    /// Where a relative path is taken from when no folder is given: the folder the CLI runs
    /// in, which the app, running in another, is told.
    pub base: Option<PathBuf>,
}

impl Access {
    /// `folders` to read and write in.
    #[cfg(test)]
    pub(crate) fn folders(folders: Vec<PathBuf>) -> Self {
        Self { write: folders, ..Self::default() }
    }

    /// Any folder.
    pub fn any() -> Self {
        Self { any: true, ..Self::default() }
    }

    /// `path` made absolute, if it may be read: it lies in a read or write folder. A relative
    /// path is taken from the first write folder (else the first read folder).
    pub fn check_read(&self, path: &Path) -> Result<PathBuf, String> {
        let absolute = self.place(path)?;
        if self.any {
            return Ok(absolute);
        }
        if !self.write.iter().chain(&self.read).any(|folder| inside(&absolute, folder)) {
            return Err(self.refusal(&absolute, "read"));
        }
        refuse_hard_link(&absolute)?;
        Ok(absolute)
    }

    /// `path` made absolute, if it may be written: it lies in a write folder, or it is `own`
    /// (the project's file, saved again as Ctrl+S does) and not in a folder that may only be
    /// read.
    pub fn check_write(&self, path: &Path, own: Option<&Path>) -> Result<PathBuf, String> {
        let absolute = self.place(path)?;
        if self.any || self.write.iter().any(|folder| inside(&absolute, folder)) {
            return Ok(absolute);
        }
        let read_only = self.read.iter().find(|folder| inside(&absolute, folder));
        if read_only.is_none() && own.is_some_and(|own| absolute == self::absolute(own)) {
            return Ok(absolute);
        }
        let mut refusal = self.refusal(&absolute, "written");
        if let Some(folder) = read_only {
            refusal.push_str(&format!(" {} may only be read.", folder.display()));
        }
        Err(refusal)
    }

    /// `path` absolute: a relative one taken from the first write (else read) folder, else
    /// from `base`, so that the app and the CLI read it alike. Device names are refused on
    /// Windows.
    fn place(&self, path: &Path) -> Result<PathBuf, String> {
        if let Some(device) = device_name(path) {
            return Err(format!("{} names the device {device}, not a file", path.display()));
        }
        let base = self.write.first().or(self.read.first()).or(self.base.as_ref());
        Ok(match base {
            Some(base) if path.is_relative() => absolute(&base.join(path)),
            _ => absolute(path),
        })
    }

    fn refusal(&self, path: &Path, access: &str) -> String {
        let list = |folders: &[PathBuf]| {
            folders.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", ")
        };
        if self.read.is_empty() && self.write.is_empty() {
            return format!(
                "{} cannot be {access}: UmlCraft may use no folder. The user names folders in \
                 the MCP server's command: `--automation-write-root <folder>` to read and write \
                 there, `--automation-read-root <folder>` to read only (`umlcraft-cli mcp setup \
                 --allow-path <folder>` registers the server with a folder to read and write).",
                path.display()
            );
        }
        let mut text = format!("{} cannot be {access}: it lies outside ", path.display());
        if access == "read" {
            text.push_str(&format!(
                "the folders UmlCraft may read: {}.",
                list(&[self.write.as_slice(), self.read.as_slice()].concat())
            ));
        } else if self.write.is_empty() {
            text.push_str("the folders UmlCraft may write: none.");
        } else {
            text.push_str(&format!("the folders UmlCraft may write: {}.", list(&self.write)));
        }
        text
    }

    /// For the live bridge. `folders`, the write folders, is what UmlCraft 0.23 and earlier
    /// read; they would read and write there and never in a read folder they do not know of.
    pub fn to_json(&self) -> Value {
        json!({
            "read": self.read,
            "write": self.write,
            "any": self.any,
            "base": self.base,
            "folders": self.write,
        })
    }

    /// From the live bridge; `folders` alone, from a CLI of UmlCraft 0.23 or earlier, are
    /// folders to read and write.
    pub fn from_json(value: &Value) -> Self {
        let paths = |key: &str| {
            value[key].as_array().map_or_else(Vec::new, |folders| {
                folders.iter().filter_map(Value::as_str).map(PathBuf::from).collect()
            })
        };
        let any = value["any"].as_bool().unwrap_or(false);
        let base = value["base"].as_str().map(PathBuf::from);
        if value.get("read").is_some() || value.get("write").is_some() {
            Self { read: paths("read"), write: paths("write"), any, base }
        } else {
            Self { read: Vec::new(), write: paths("folders"), any, base }
        }
    }
}

/// Whether the absolute `path` lies in `folder`, compared by whole components (`/work2` is not
/// in `/work`), on Windows regardless of case.
fn inside(path: &Path, folder: &Path) -> bool {
    let folder = absolute(folder);
    let mut components = path.components();
    folder.components().all(|f| {
        components.next().is_some_and(|c| {
            let (c, f) = (c.as_os_str(), f.as_os_str());
            if cfg!(windows) {
                c.to_string_lossy().to_lowercase() == f.to_string_lossy().to_lowercase()
            } else {
                c == f
            }
        })
    })
}

/// A file with another name besides this one may lie outside the folders while this name lies
/// inside, and nothing tells where the other is: refused. Windows tells the count only through
/// a call that needs `unsafe` code, which this crate does not have, so there it is not checked.
fn refuse_hard_link(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.nlink() > 1) {
            return Err(format!(
                "{} cannot be read: it has more than one name (a hard link), and another may \
                 lie outside the folders UmlCraft may use.",
                path.display()
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// The Windows device `path` names (`NUL`, `com1.txt`), whatever its folder: Windows opens the
/// device, not a file. Elsewhere these are plain names.
fn device_name(path: &Path) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    path.components().find_map(|c| {
        let std::path::Component::Normal(name) = c else { return None };
        let name = name.to_string_lossy();
        is_device_name(&name).then(|| name.into_owned())
    })
}

/// Whether Windows takes the file name `name` for a device (`NUL`, `com1.txt`, `CONOUT$`),
/// on any system.
pub fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered("COM")
        || numbered("LPT")
}

/// `path` absolute and without `.` and `..`, also for files that do not exist yet: the
/// existing part is canonicalized (links resolved), the rest appended. On Unix
/// `std::path::absolute` keeps `..`, and one after a folder that does not exist yet survives
/// canonicalizing; such a path is resolved again with its `..` taken back, so that
/// `allowed/new/../../x` counts as the `x` beside `allowed` that writing it reaches.
pub(crate) fn absolute(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let resolved = resolve(&path);
    let dotted = resolved
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir));
    if !dotted {
        return resolved;
    }
    // The `..` left lie after the existing part, which is canonical: going up from it is going
    // up on the disk, so taking them back leaves none, and the rest only needs resolving again.
    resolve(&lexical(&resolved))
}

/// `path` with `.` dropped and each `..` taking back the component before it.
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The existing part of `path` canonicalized, the rest appended as it is.
fn resolve(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(canonical) = std::fs::canonicalize(existing) {
            let mut out = strip_verbatim(canonical);
            out.extend(rest.iter().rev());
            return out;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Windows' canonical paths start with `\\?\`; paths given by people do not.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path,
    }
}

/// A project of the MCP server's own, when the app is not running: in memory, opened from and
/// saved to files the [`Access`] allows. Texts are measured in Arial, the diagram font; the
/// diagrams are drawn as in Astah unless [`Host::set_display`] says otherwise.
pub struct Headless {
    doc: Document,
    path: Option<PathBuf>,
    active: Option<Id>,
    measure: Displayed<ArialMeasure>,
}

impl Headless {
    /// An empty project with one class diagram.
    pub fn new() -> Self {
        Self::with(new_document("Project"), None)
    }

    pub fn with(doc: Document, path: Option<PathBuf>) -> Self {
        let active = first_diagram(doc.model());
        let measure = Displayed { measure: ArialMeasure, display: Display::default() };
        Self { doc, path, active, measure }
    }

    /// The project drawn as `display` says.
    pub fn drawn_as(mut self, display: Display) -> Self {
        self.measure.display = display;
        self
    }

    /// Whether anything happened to the project yet: an edit, or a file opened. An edit taken
    /// back by a failed batch is none; the revision counts it all the same.
    pub fn touched(&self) -> bool {
        self.doc.can_undo() || self.doc.can_redo() || self.path.is_some()
    }
}

impl Default for Headless {
    fn default() -> Self {
        Self::new()
    }
}

impl Host for Headless {
    fn document(&self) -> &Document {
        &self.doc
    }

    fn parts(&mut self) -> (&mut Document, &dyn TextMeasure) {
        (&mut self.doc, &self.measure)
    }

    fn label(&self, tool: &str) -> String {
        tool.to_owned()
    }

    fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn live(&self) -> bool {
        false
    }

    fn active_diagram(&self) -> Option<Id> {
        self.active.filter(|&d| self.doc.model().view(d).is_some())
    }

    fn selection(&self) -> Vec<Id> {
        Vec::new()
    }

    fn show_diagram(&mut self, diagram: Id) {
        self.active = Some(diagram);
    }

    fn replace(&mut self, doc: Document, path: Option<PathBuf>) -> Result<(), String> {
        *self = Self::with(doc, path).drawn_as(self.measure.display);
        Ok(())
    }

    fn saved(&mut self, path: PathBuf) {
        self.path = Some(path);
    }

    // Nobody sees a selection here.
    fn select(&mut self, _presentations: Vec<Id>) {}

    fn set_display(&mut self, display: Display) {
        self.measure.display = display;
    }
}

/// Opens the UmlCraft project at `path`.
pub fn open(path: &Path) -> Result<Document, String> {
    let (model, version) =
        umlcraft_format::load_versioned(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut doc = Document::new(model);
    // Version 1 stored no geometry for sequence diagrams.
    if version < 2 {
        umlcraft_notation::sequence_edit::upgrade_document(&mut doc);
    }
    Ok(doc)
}

/// A new project named `name` with one class diagram and no history.
pub fn new_document(name: &str) -> Document {
    let mut doc = Document::new(Model::new(name));
    let root = doc.model().root();
    doc.edit("", |tx| edit::create_diagram(tx, root, DiagramKind::Class, "Class diagram"))
        .expect("a model can always own a class diagram");
    doc.clear_history();
    doc
}

/// The first diagram of the model, in tree order.
pub fn first_diagram(model: &Model) -> Option<Id> {
    model.subtree(model.root()).into_iter().find(|&id| model.view(id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_allows_files_in_its_folders_and_the_projects_own() {
        let dir = std::env::temp_dir().join("umlcraft-mcp-access");
        std::fs::create_dir_all(&dir).unwrap();
        let access = Access::folders(vec![dir.clone()]);
        assert!(access.check_write(&dir.join("new").join("a.ucraft"), None).is_ok());
        // Leaving the folder with `..` does not count as inside it, also after a folder that
        // does not exist yet; going back into it does.
        assert!(access.check_write(&dir.join("..").join("b.ucraft"), None).is_err());
        let up = dir.join("missing").join("..").join("..").join("b.ucraft");
        assert!(access.check_write(&up, None).is_err(), "{:?}", access.check_write(&up, None));
        let back = dir.join("missing").join("..").join("c.ucraft");
        assert_eq!(access.check_write(&back, None), Ok(absolute(&dir).join("c.ucraft")));
        let own = std::env::temp_dir().join("own.ucraft");
        assert!(access.check_write(&own, Some(&own)).is_ok());
        assert!(access.check_read(&own).is_err(), "only saving the own file is allowed");
        assert!(Access::default().check_write(&own, None).is_err());
        assert!(Access::any().check_write(&own, None).is_ok());
    }

    #[test]
    fn the_live_bridge_carries_both_lists_and_reads_older_clis() {
        let access = Access {
            read: vec![PathBuf::from("/in")],
            write: vec![PathBuf::from("/out")],
            ..Access::default()
        };
        assert_eq!(Access::from_json(&access.to_json()), access);
        // UmlCraft 0.23 sent its folders to read and write as `folders`.
        let old = json!({ "folders": ["/both"], "any": false });
        assert_eq!(Access::from_json(&old), Access::folders(vec![PathBuf::from("/both")]));
        // And reads the write folders from there.
        assert_eq!(access.to_json()["folders"], json!(["/out"]));
    }

    #[test]
    fn folders_compare_whole_names() {
        let base = std::env::temp_dir().join(format!("umlcraft-mcp-names-{}", std::process::id()));
        let root = base.join("root");
        std::fs::create_dir_all(&root).unwrap();
        let access = Access::folders(vec![root.clone()]);
        assert!(access.check_write(&base.join("root-other").join("x.ucraft"), None).is_err());
        assert!(access.check_write(&base.join("rootx.ucraft"), None).is_err());
        assert!(access.check_write(&root.join("x.ucraft"), None).is_ok());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_ignores_case_and_refuses_devices() {
        let root = std::env::temp_dir().join(format!("umlcraft-mcp-case-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let access = Access::folders(vec![root.clone()]);
        let upper = PathBuf::from(root.to_string_lossy().to_uppercase()).join("a.ucraft");
        assert!(access.check_write(&upper, None).is_ok(), "{:?}", access.check_write(&upper, None));
        for device in ["NUL", "nul.ucraft", "COM1.svg", "con", "LPT9.png"] {
            assert!(access.check_write(&root.join(device), None).is_err(), "{device}");
            assert!(Access::any().check_read(Path::new(device)).is_err(), "{device}");
        }
        assert!(access.check_write(&root.join("console.ucraft"), None).is_ok());
        assert!(access.check_write(&root.join("COM10.svg"), None).is_ok());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Without a folder, a relative path is taken from the folder the CLI runs in, also by the
    /// app, which runs in another.
    #[test]
    fn a_relative_path_without_folders_is_the_clis() {
        let cli = std::env::temp_dir().join("umlcraft-mcp-cli-folder");
        let access = Access { any: true, base: Some(cli.clone()), ..Access::default() };
        let app = Access::from_json(&access.to_json());
        assert_eq!(app, access);
        assert_eq!(app.check_read(Path::new("p.ucraft")), Ok(absolute(&cli.join("p.ucraft"))));
        // A folder given comes first.
        let out = std::env::temp_dir().join("umlcraft-mcp-out");
        let access = Access { write: vec![out.clone()], ..access };
        assert_eq!(access.check_read(Path::new("p.ucraft")), Ok(absolute(&out.join("p.ucraft"))));
    }
}
