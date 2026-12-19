//! StarUML project files (`.mdj`): import into a model.
//!
//! An `.mdj` file is UTF-8 JSON: a `Project` object whose `ownedElements` hold the models,
//! packages, classifiers and diagrams. Every object names its metaclass in `_type` and has an
//! `_id`; references are `{"$ref": "<id>"}`. A diagram's `ownedViews` hold the boxes and lines,
//! each naming the element it shows in `model`; a line names the views it joins in `tail` and
//! `head` and keeps its route in `points` (`x:y;x:y;…`, from the tail's border to the head's).

mod map;

pub use map::Imported;

use std::path::Path;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum MdjError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Not JSON, or nested deeper than the reader allows.
    #[error("not a StarUML project: {0}")]
    Json(#[from] serde_json::Error),
    /// JSON, but without a `Project` at the top.
    #[error("not a StarUML project: there is no project at the top")]
    NoProject,
    #[error("the StarUML project is too large")]
    TooLarge,
}

/// The largest file read. Projects of a few hundred classes need a few MB.
const MAX_FILE: u64 = 256 << 20;

/// Reads an `.mdj` file into a new model.
pub fn import(path: &Path) -> Result<Imported, MdjError> {
    if std::fs::metadata(path)?.len() > MAX_FILE {
        return Err(MdjError::TooLarge);
    }
    import_str(&std::fs::read_to_string(path)?)
}

/// Reads the text of an `.mdj` file into a new model.
pub fn import_str(text: &str) -> Result<Imported, MdjError> {
    let project: serde_json::Value = serde_json::from_str(text)?;
    map::import(&project).ok_or(MdjError::NoProject)
}
