//! What the parser reads from a dump: tables with their columns and constraints, neutral to
//! the dialect.

use std::collections::BTreeMap;
use std::fmt;

use indexmap::IndexMap;
use umlcraft_model::ErAction;

use crate::dialect::Dialect;

/// A table's schema and name. MySQL has no schemas here (`""`); PostgreSQL's names without
/// a schema are in `public`. Unquoted PostgreSQL names are lower case, as the server keeps
/// them.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct TableKey {
    pub schema: String,
    pub name: String,
}

impl TableKey {
    pub fn new(schema: impl Into<String>, name: impl Into<String>) -> Self {
        Self { schema: schema.into(), name: name.into() }
    }

    /// Whether the schema is the one names go without (`public`, or none).
    pub fn in_default_schema(&self) -> bool {
        self.schema.is_empty() || self.schema == "public"
    }
}

impl fmt::Display for TableKey {
    /// The name as the diagram shows it: with the schema only outside the default one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.in_default_schema() {
            f.write_str(&self.name)
        } else {
            write!(f, "{}.{}", self.schema, self.name)
        }
    }
}

/// Everything the import needs from a dump.
#[derive(Clone, PartialEq, Debug)]
pub struct Schema {
    pub dialect: Dialect,
    /// In the order of the dump.
    pub tables: IndexMap<TableKey, Table>,
    /// PostgreSQL's domains and enumerated types, in the order of the dump.
    pub types: IndexMap<TableKey, UserType>,
    /// The database's name, if the dump names it (header, `USE`, `CREATE DATABASE`).
    pub database: Option<String>,
    /// Statements that were not needed, counted by their first words (`INSERT INTO`).
    pub skipped: BTreeMap<String, usize>,
    /// Statements or parts of them that could not be read; each costs only itself.
    pub problems: Vec<Problem>,
    /// Lines of statements that were not UTF-8 and were read as Windows-1252.
    pub recoded: Vec<usize>,
    /// Partitions folded into their parent table (they are not drawn).
    pub partitions: usize,
}

impl Schema {
    pub fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            tables: IndexMap::new(),
            types: IndexMap::new(),
            database: None,
            skipped: BTreeMap::new(),
            problems: Vec::new(),
            recoded: Vec::new(),
            partitions: 0,
        }
    }

    /// The schemas that have tables, in the order they first appear.
    pub fn schemas(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for key in self.tables.keys() {
            if !out.contains(&key.schema) {
                out.push(key.schema.clone());
            }
        }
        out
    }

    /// The table a reference names: exactly, or else ignoring case (MySQL on Windows and
    /// macOS keeps table names without case).
    pub fn find(&self, key: &TableKey) -> Option<&TableKey> {
        if let Some((k, _)) = self.tables.get_key_value(key) {
            return Some(k);
        }
        self.tables.keys().find(|k| {
            k.schema.eq_ignore_ascii_case(&key.schema) && k.name.eq_ignore_ascii_case(&key.name)
        })
    }

    /// The table [`Schema::find`] finds, to change.
    pub(crate) fn table_mut(&mut self, key: &TableKey) -> Option<&mut Table> {
        let found = self.find(key)?.clone();
        self.tables.get_mut(&found)
    }

    pub fn skipped_total(&self) -> usize {
        self.skipped.values().sum()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    pub key: TableKey,
    /// The line of its `CREATE TABLE`.
    pub line: usize,
    pub columns: Vec<Column>,
    /// Empty without a primary key.
    pub primary_key: Vec<String>,
    /// Unique keys; a column with a prefix length (`body(50)`) is unique by its start only.
    pub uniques: Vec<Vec<String>>,
    pub foreign_keys: Vec<ForeignKey>,
    /// `CHECK` constraints of the table, their conditions as written.
    pub checks: Vec<String>,
    /// Indexes that are not unique (those are in `uniques`).
    pub indexes: Vec<Index>,
    pub comment: Option<String>,
}

impl Table {
    pub fn new(key: TableKey, line: usize) -> Self {
        Self {
            key,
            line,
            columns: Vec::new(),
            primary_key: Vec::new(),
            uniques: Vec::new(),
            foreign_keys: Vec::new(),
            checks: Vec::new(),
            indexes: Vec::new(),
            comment: None,
        }
    }

    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }

    pub fn column_mut(&mut self, name: &str) -> Option<&mut Column> {
        self.columns.iter_mut().find(|c| c.name == name)
    }

    /// Where column `name` is: the column spelled so, else with `ignore_case` (MySQL, whose
    /// column names have no case) one spelled with other case.
    pub fn column_index(&self, name: &str, ignore_case: bool) -> Option<usize> {
        let exact = self.columns.iter().position(|c| c.name == name);
        let other_case = || self.columns.iter().position(|c| same_name(&c.name, name));
        exact.or_else(|| if ignore_case { other_case() } else { None })
    }
}

/// Whether two names are the same without regard to case.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Column {
    pub name: String,
    /// The type as written (`int unsigned`, `character varying(50)`, `enum('a','b')`).
    pub datatype: String,
    pub not_null: bool,
    /// The default as SQL, a string in single quotes (`'A1'`, `'it''s'`; introducers and
    /// casts left out), or the expression of a generated column; `None` also for `DEFAULT
    /// NULL`.
    pub default: Option<String>,
    /// MySQL's `ON UPDATE CURRENT_TIMESTAMP`: what follows `ON UPDATE`.
    pub on_update: Option<String>,
    pub comment: Option<String>,
    /// `GENERATED ALWAYS AS (…)` or MySQL's `AS (…)`; identity columns are not.
    pub generated: bool,
    /// A generated column without `STORED`: computed when read.
    pub virtual_column: bool,
    /// `AUTO_INCREMENT`, an identity column, a `serial` or a default from a sequence.
    pub auto_increment: bool,
    /// The condition of a `CHECK` written with the column.
    pub check: Option<String>,
}

/// An index: `CREATE INDEX`, or MySQL's `KEY`/`INDEX` in the table.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Index {
    pub name: String,
    /// The columns; one indexed by its start only with MySQL's prefix length (`body(100)`).
    pub columns: Vec<String>,
}

/// `CREATE DOMAIN` or `CREATE TYPE … AS ENUM`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct UserType {
    /// The type a domain is based on as written; empty for an enumeration.
    pub datatype: String,
    /// The values of an enumeration.
    pub values: Vec<String>,
    pub not_null: bool,
    /// As SQL, as [`Column::default`].
    pub default: Option<String>,
    pub check: Option<String>,
    pub comment: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    pub target: TableKey,
    /// Empty when the reference names no columns (it means the primary key).
    pub target_columns: Vec<String>,
    pub on_delete: Option<ErAction>,
    pub on_update: Option<ErAction>,
}

/// Something the parser could not read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    pub line: usize,
    pub kind: ProblemKind,
    /// The start of what was not understood, on one line.
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProblemKind {
    /// A whole statement (`CREATE TABLE` without a name, …).
    Statement,
    /// A column definition.
    Column,
    /// A key or reference.
    Constraint,
    /// `ALTER TABLE` or `COMMENT ON` for a table the dump does not create.
    UnknownTable,
}
