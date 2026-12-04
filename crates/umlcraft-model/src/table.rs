//! Settings of requirement tables: diagrams that list the requirements of their package in rows
//! of identifier, name and text. A table stores only these settings; its rows follow the model.

use serde::{Deserialize, Serialize};

/// Which requirements a requirement table lists, in what order and with which columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequirementTableProps {
    #[serde(default = "yes")]
    pub show_id: bool,
    #[serde(default = "yes")]
    pub show_name: bool,
    #[serde(default = "yes")]
    pub show_text: bool,
    #[serde(default)]
    pub order: TableOrder,
    /// Also list the requirements of the packages inside the table's package.
    #[serde(default = "yes")]
    pub subpackages: bool,
    /// How many levels of requirements nested in requirements to list; `None` lists all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<u8>,
}

fn yes() -> bool {
    true
}

impl Default for RequirementTableProps {
    fn default() -> Self {
        Self {
            show_id: true,
            show_name: true,
            show_text: true,
            order: TableOrder::default(),
            subpackages: true,
            levels: None,
        }
    }
}

/// How a requirement table sorts its rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TableOrder {
    /// As the model tree lists them: a requirement's children below it.
    #[default]
    Structure,
    IdAscending,
    IdDescending,
    NameAscending,
    NameDescending,
    TextAscending,
    TextDescending,
}

impl TableOrder {
    pub const ALL: [Self; 7] = [
        Self::Structure,
        Self::IdAscending,
        Self::IdDescending,
        Self::NameAscending,
        Self::NameDescending,
        Self::TextAscending,
        Self::TextDescending,
    ];
}
