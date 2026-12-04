//! CRUD matrices: which functions (use cases, processes, actions) create, read, update or
//! delete which data (ER entities, classes).
//!
//! A matrix diagram keeps its two axes ([`CrudMatrixProps`]): rows of functions and columns
//! of data, each in groups named after the diagram they came from. What a function does with
//! the data is not the matrix's but the model's ([`CrudAccessProps`]), so every matrix showing
//! the same pair shows the same letters, as in Astah. Group and total cells are computed: the
//! letters of the cells they sum up.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::id::Id;

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

/// What a function does with data: any of create, read, update and delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
pub struct Crud {
    pub create: bool,
    pub read: bool,
    pub update: bool,
    pub delete: bool,
}

impl Crud {
    /// The letters of `text` (`"CR"`, `"r, u"`), in any order and case; anything else is
    /// ignored.
    pub fn parse(text: &str) -> Self {
        let has = |c: char| text.chars().any(|t| t.eq_ignore_ascii_case(&c));
        Self { create: has('C'), read: has('R'), update: has('U'), delete: has('D') }
    }

    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    /// Everything either does.
    pub fn union(self, other: Self) -> Self {
        Self {
            create: self.create || other.create,
            read: self.read || other.read,
            update: self.update || other.update,
            delete: self.delete || other.delete,
        }
    }
}

/// The letters in the order C, R, U, D.
impl fmt::Display for Crud {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, letter) in
            [(self.create, 'C'), (self.read, 'R'), (self.update, 'U'), (self.delete, 'D')]
        {
            if on {
                write!(f, "{letter}")?;
            }
        }
        Ok(())
    }
}

impl From<Crud> for String {
    fn from(crud: Crud) -> Self {
        crud.to_string()
    }
}

impl From<String> for Crud {
    fn from(text: String) -> Self {
        Self::parse(&text)
    }
}

/// What `function` does with `data`. It belongs to the function's package and refers to both
/// strongly: it goes when either goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrudAccessProps {
    pub function: Id,
    pub data: Id,
    pub access: Crud,
}

/// A group of rows or columns: the elements taken from one diagram, under its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrudGroup {
    /// The diagram the members came from; without one the group has no header of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram: Option<Id>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Id>,
}

/// The axes of a CRUD matrix and what it shows of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrudMatrixProps {
    /// The functions, top to bottom.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<CrudGroup>,
    /// The data, left to right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<CrudGroup>,
    /// Show a row for each group of rows, summing up its members.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub row_groups: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub column_groups: bool,
    /// Show a total row below the rows.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub row_totals: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub column_totals: bool,
    /// Put a data flow process's number before its name.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub process_ids: bool,
    /// Name ER entities by their physical (database) names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub physical_names: bool,
}

impl Default for CrudMatrixProps {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            columns: Vec::new(),
            row_groups: true,
            column_groups: true,
            row_totals: true,
            column_totals: true,
            process_ids: true,
            physical_names: false,
        }
    }
}

impl CrudMatrixProps {
    /// Every element and diagram the axes refer to.
    pub fn references(&self) -> impl Iterator<Item = Id> + '_ {
        self.rows
            .iter()
            .chain(&self.columns)
            .flat_map(|g| g.diagram.iter().chain(&g.members).copied())
    }

    pub fn references_mut(&mut self) -> impl Iterator<Item = &mut Id> {
        self.rows
            .iter_mut()
            .chain(self.columns.iter_mut())
            .flat_map(|g| g.diagram.iter_mut().chain(g.members.iter_mut()))
    }

    /// Takes `target` off the axes; a group whose diagram it was keeps its members. Returns
    /// whether anything changed.
    pub fn unlink(&mut self, target: Id) -> bool {
        let mut changed = false;
        for group in self.rows.iter_mut().chain(self.columns.iter_mut()) {
            if group.diagram == Some(target) {
                group.diagram = None;
                changed = true;
            }
            let len = group.members.len();
            group.members.retain(|&m| m != target);
            changed |= group.members.len() != len;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_read_and_write_in_crud_order() {
        let crud = Crud::parse("dr, c");
        assert_eq!(crud.to_string(), "CRD");
        assert_eq!(Crud::parse("").to_string(), "");
        assert_eq!(crud.union(Crud::parse("U")).to_string(), "CRUD");
        assert_eq!(Crud::from(String::from(crud)), crud);
    }
}
