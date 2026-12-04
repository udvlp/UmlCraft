//! The elements of data flow diagrams: processes, external entities, data stores, anchors and
//! the data flows between them.
//!
//! All of them belong to a package. External entities and data stores are named elements that
//! several diagrams show (the customer of a context diagram is the customer of its levels);
//! a process belongs to one diagram, and may refer to the diagram that shows its inside
//! ([`DfdProcessProps::detail`]). An anchor marks where a flow of a detail diagram leaves it
//! for the level above. A data flow's name is the data it carries.
//!
//! The same elements are drawn in DeMarco's or Gane and Sarson's notation, chosen per diagram
//! ([`DfdNotation`]).

use serde::{Deserialize, Serialize};

use crate::id::Id;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// How a data flow diagram draws its elements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DfdNotation {
    /// Processes as circles, data stores between two lines, external entities as boxes.
    #[default]
    DeMarco,
    /// Processes as rounded boxes with their number above and their operation below, data
    /// stores open on the right with a cell for their number, external entities as two
    /// overlapping boxes.
    GaneSarson,
}

impl DfdNotation {
    pub const ALL: [Self; 2] = [Self::DeMarco, Self::GaneSarson];
}

/// A process: what is done to the data. Its number (`1`, `1.2`) is the user's own; a process
/// shown in more detail by a diagram of its own refers to that diagram.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DfdProcessProps {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identifier: String,
    /// Gane and Sarson: who or what does it, shown below the name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub operation: String,
    /// The data flow diagram that shows the process's inside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Id>,
}

/// A data flow from `source` to `target`, both processes, external entities, data stores or
/// anchors. Its name is the data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataFlowProps {
    pub source: Id,
    pub target: Id,
    /// Data flows both ways: an arrowhead at either end.
    #[serde(default, skip_serializing_if = "is_default")]
    pub both_ways: bool,
}
