//! Reading the statements the import needs: `CREATE TABLE`,
//! `ALTER TABLE … ADD PRIMARY KEY | UNIQUE | FOREIGN KEY`, `ALTER COLUMN … ADD GENERATED … AS
//! IDENTITY | SET DEFAULT nextval(…)`, `MODIFY | CHANGE` (MySQL), `ATTACH PARTITION`,
//! `CREATE [UNIQUE] INDEX`, `COMMENT ON TABLE | COLUMN`; `USE`/`CREATE DATABASE` for the name and
//! `CREATE VIEW` for the placeholder tables of older `mysqldump`s.
//!
//! The parser is tolerant on purpose: it looks for the few things it needs and steps over
//! table and column options it does not know, so that one unusual clause does not lose a
//! table. Types stay as written. Everything else is counted by its first words.

use std::borrow::Cow;
use std::collections::HashSet;

use crate::dialect::{Dialect, header_database};
use crate::ir::{
    Column, ForeignKey, Index, Problem, ProblemKind, Schema, Table, TableKey, UserType, same_name,
};
use crate::split::{backslash_escapes, dollar_quoted, opens_quote, quoted_end, split};
use umlcraft_model::ErAction;

/// Reads `bytes` as a dump in `dialect`.
pub fn parse(bytes: &[u8], dialect: Dialect) -> Schema {
    let mut p = Parser {
        schema: Schema::new(dialect),
        views: HashSet::new(),
        partitions: HashSet::new(),
        virtual_tables: Vec::new(),
    };
    p.schema.database = header_database(bytes);
    for statement in split(bytes, dialect) {
        let head = head_words(&statement.text);
        let first = head.first().map_or("", String::as_str);
        let handled = matches!(first, "CREATE" | "ALTER" | "COMMENT" | "USE") && {
            let text = decode(&statement.text);
            if matches!(text, Cow::Owned(_)) {
                p.schema.recoded.push(statement.line);
            }
            let database = p.schema.database.clone();
            let s = Stmt::new(&text, dialect, database.as_deref());
            p.statement(&s, statement.line)
        };
        if !handled {
            let kind = head.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
            *p.schema
                .skipped
                .entry(if kind.is_empty() { "?".into() } else { kind })
                .or_default() += 1;
        }
    }
    p.finish()
}

struct Parser {
    schema: Schema,
    views: HashSet<TableKey>,
    partitions: HashSet<TableKey>,
    /// SQLite's virtual tables (`CREATE VIRTUAL TABLE … USING fts5(…)`), in lower case.
    virtual_tables: Vec<String>,
}

impl Parser {
    /// True if the statement was used.
    fn statement(&mut self, s: &Stmt, line: usize) -> bool {
        let mut i = 0;
        if s.is(0, "USE") {
            if let Some(name) = s.ident(1) {
                self.schema.database.get_or_insert(name);
            }
            return false;
        }
        if s.is(0, "COMMENT") && s.is(1, "ON") {
            return self.comment(s, line);
        }
        if s.is(0, "ALTER") && s.is(1, "TABLE") {
            return self.alter(s, line);
        }
        if !s.is(0, "CREATE") {
            return false;
        }
        i += 1;
        if s.is(i, "OR") && s.is(i + 1, "REPLACE") {
            i += 2;
        }
        if s.is(i, "GLOBAL") || s.is(i, "LOCAL") {
            i += 1;
        }
        if s.is(i, "TEMPORARY") || s.is(i, "TEMP") || s.is(i, "UNLOGGED") {
            i += 1;
        }
        if s.is(i, "VIRTUAL") && s.is(i + 1, "TABLE") {
            let mut j = i + 2;
            if s.is(j, "IF") {
                j += 3;
            }
            if let Some(key) = s.table_name(&mut j) {
                self.virtual_tables.push(key.name.to_lowercase());
            }
            return false;
        }
        if s.is(i, "TABLE") {
            return self.create_table(s, i + 1, line);
        }
        if s.is(i, "UNIQUE") && s.is(i + 1, "INDEX") {
            return self.index(s, i + 2, true);
        }
        if s.is(i, "INDEX") {
            return self.index(s, i + 1, false);
        }
        if s.is(i, "DOMAIN") {
            return self.domain(s, i + 1);
        }
        if s.is(i, "TYPE") {
            return self.enumeration(s, i + 1);
        }
        if s.is(i, "DATABASE") || (s.is(i, "SCHEMA") && s.dialect.is_mysql()) {
            let mut j = i + 1;
            if s.is(j, "IF") {
                j += 3;
            }
            if let Some(name) = s.ident(j) {
                self.schema.database.get_or_insert(name);
            }
            return false;
        }
        // CREATE [ALGORITHM=…] [DEFINER=…] [SQL SECURITY …] VIEW name AS …
        let view =
            (i..s.toks.len().min(40)).take_while(|&k| !s.is(k, "AS")).find(|&k| s.is(k, "VIEW"));
        if let Some(k) = view {
            let mut j = k + 1;
            if let Some(key) = s.table_name(&mut j) {
                self.views.insert(key);
            }
        }
        false
    }

    fn create_table(&mut self, s: &Stmt, mut i: usize, line: usize) -> bool {
        if s.is(i, "IF") && s.is(i + 1, "NOT") && s.is(i + 2, "EXISTS") {
            i += 3;
        }
        let Some(key) = s.table_name(&mut i) else {
            self.problem(line, ProblemKind::Statement, s.text(0, s.toks.len()));
            return true;
        };
        if s.is(i, "PARTITION") && s.is(i + 1, "OF") {
            self.partitions.insert(key);
            return true;
        }
        if !s.punct(i, b'(') {
            // CREATE TABLE … AS SELECT / LIKE: nothing to read.
            return false;
        }
        let close = s.close(i);
        let mut table = Table::new(key, line);
        for (a, b) in s.commas(i + 1, close) {
            if a == b {
                continue;
            }
            if s.starts_constraint(a) {
                if !constraint(s, a, b, &mut table) {
                    self.problem(line, ProblemKind::Constraint, s.text(a, b));
                }
            } else if !s.is(a, "LIKE") && !is_period(s, a, b) && !column(s, a, b, &mut table) {
                self.problem(line, ProblemKind::Column, s.text(a, b));
            }
        }
        // Table options: COMMENT='…' (MySQL), up to the partitions, which have their own.
        let mut depth = 0usize;
        for k in close + 1..s.toks.len() {
            if s.punct(k, b'(') {
                depth += 1;
            } else if s.punct(k, b')') {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && s.is(k, "PARTITION") {
                break;
            } else if depth == 0 && s.is(k, "COMMENT") {
                let v = if s.punct(k + 1, b'=') { k + 2 } else { k + 1 };
                if let Some(text) = s.string(v) {
                    table.comment = Some(text.to_owned());
                }
            }
        }
        self.schema.tables.insert(table.key.clone(), table);
        true
    }

    fn alter(&mut self, s: &Stmt, line: usize) -> bool {
        let mut i = 2;
        if s.is(i, "ONLY") {
            i += 1;
        }
        if s.is(i, "IF") && s.is(i + 1, "EXISTS") {
            i += 2;
        }
        let Some(key) = s.table_name(&mut i) else { return false };
        // A partition's keys and columns are its parent's.
        if self.partitions.contains(&key) {
            return false;
        }
        if s.punct(i, b'*') {
            i += 1;
        }
        let mut handled = false;
        for (a, b) in s.commas(i, s.toks.len()) {
            if s.is(a, "ATTACH") && s.is(a + 1, "PARTITION") {
                let mut j = a + 2;
                if let Some(part) = s.table_name(&mut j) {
                    self.partitions.insert(part);
                    handled = true;
                }
                continue;
            }
            // pg_dump numbers columns so: `ALTER COLUMN id ADD GENERATED … AS IDENTITY (…)`
            // or `ALTER COLUMN id SET DEFAULT nextval(…)` with a sequence of its own.
            if s.is(a, "ALTER") {
                let c = if s.is(a + 1, "COLUMN") { a + 2 } else { a + 1 };
                let identity = s.is(c + 1, "ADD") && (c + 2..b).any(|k| s.is(k, "IDENTITY"));
                let sequence = s.is(c + 1, "SET")
                    && s.is(c + 2, "DEFAULT")
                    && s.value(c + 3, b).as_deref().is_some_and(is_sequence);
                let column = s.ident(c);
                if let (true, Some(column)) = (identity || sequence, column)
                    && let Some(col) =
                        self.schema.table_mut(&key).and_then(|t| column_of(s, t, &column))
                {
                    col.auto_increment = true;
                    handled = true;
                }
                continue;
            }
            // MySQL (phpMyAdmin): `MODIFY id int NOT NULL AUTO_INCREMENT`, `CHANGE a b int`.
            if s.is(a, "MODIFY") || s.is(a, "CHANGE") {
                let Some(table) = self.schema.table_mut(&key) else {
                    self.problem(line, ProblemKind::UnknownTable, s.text(0, s.toks.len()));
                    return true;
                };
                if !redefine(s, a, b, table) {
                    self.problem(line, ProblemKind::Column, s.text(a, b));
                }
                handled = true;
                continue;
            }
            if !s.is(a, "ADD") {
                continue;
            }
            let Some(table) = self.schema.table_mut(&key) else {
                self.problem(line, ProblemKind::UnknownTable, s.text(0, s.toks.len()));
                return true;
            };
            let c = a + 1;
            let ok = if s.starts_constraint(c) {
                constraint(s, c, b, table)
            } else {
                let c = if s.is(c, "COLUMN") { c + 1 } else { c };
                let c = if s.is(c, "IF") { c + 3 } else { c };
                column(s, c, b, table)
            };
            if !ok {
                self.problem(line, ProblemKind::Constraint, s.text(a, b));
            }
            handled = true;
        }
        handled
    }

    /// `CREATE [UNIQUE] INDEX [CONCURRENTLY] [IF NOT EXISTS] [name] [USING method] ON table
    /// (columns)`, from after `INDEX`.
    fn index(&mut self, s: &Stmt, mut i: usize, unique: bool) -> bool {
        if s.is(i, "CONCURRENTLY") {
            i += 1;
        }
        if s.is(i, "IF") && s.is(i + 1, "NOT") && s.is(i + 2, "EXISTS") {
            i += 3;
        }
        let unnamed = s.is(i, "ON") || s.is(i, "USING");
        let name = if unnamed { None } else { s.ident(i) }.unwrap_or_default();
        let Some(on) = (i..s.toks.len()).find(|&k| s.is(k, "ON")) else { return false };
        i = on + 1;
        if s.is(i, "ONLY") {
            i += 1;
        }
        let Some(key) = s.table_name(&mut i) else { return false };
        if s.is(i, "USING") {
            i += 2;
        }
        if !s.punct(i, b'(') {
            return false;
        }
        let close = s.close(i);
        // Expressions and partial indexes do not make plain columns unique.
        if (close + 1..s.toks.len()).any(|k| s.is(k, "WHERE")) {
            return false;
        }
        let Some(columns) = s.ident_list(i, true) else { return false };
        let Some(t) = self.schema.table_mut(&key) else { return false };
        if unique {
            t.uniques.push(columns);
        } else {
            t.indexes.push(Index { name, columns });
        }
        true
    }

    /// `CREATE DOMAIN name [AS] type [COLLATE …] [DEFAULT …] [CONSTRAINT …] [NOT NULL] [CHECK
    /// (…)]…`, from after `DOMAIN`.
    fn domain(&mut self, s: &Stmt, mut i: usize) -> bool {
        let Some(key) = s.table_name(&mut i) else { return false };
        if s.is(i, "AS") {
            i += 1;
        }
        let ends = ["COLLATE", "DEFAULT", "CONSTRAINT", "NOT", "NULL", "CHECK"];
        let end = s.toks.len();
        let at_end = |k: usize| ends.iter().any(|w| s.is(k, w));
        let tail = (i..end).find(|&k| at_end(k)).unwrap_or(end);
        let mut t = UserType { datatype: s.text(i, tail), ..UserType::default() };
        let mut k = tail;
        while k < end {
            if s.is(k, "NOT") && s.is(k + 1, "NULL") {
                t.not_null = true;
            } else if s.is(k, "DEFAULT") {
                let stop = (k + 1..end).find(|&j| j > k + 1 && at_end(j)).unwrap_or(end);
                t.default = s.value(k + 1, stop);
                k = stop;
                continue;
            } else if s.is(k, "CHECK") && s.punct(k + 1, b'(') {
                let close = s.close(k + 1);
                t.check = Some(s.inner(k + 1, close));
                k = close;
            }
            k += 1;
        }
        self.schema.types.insert(key, t);
        true
    }

    /// `CREATE TYPE name AS ENUM ('a', 'b')`, from after `TYPE`; other types are not read.
    fn enumeration(&mut self, s: &Stmt, mut i: usize) -> bool {
        let Some(key) = s.table_name(&mut i) else { return false };
        if !(s.is(i, "AS") && s.is(i + 1, "ENUM") && s.punct(i + 2, b'(')) {
            return false;
        }
        let close = s.close(i + 2);
        let values =
            s.commas(i + 3, close).into_iter().filter_map(|(a, _)| s.string(a)).map(str::to_owned);
        let t = UserType { values: values.collect(), ..UserType::default() };
        self.schema.types.insert(key, t);
        true
    }

    fn comment(&mut self, s: &Stmt, line: usize) -> bool {
        let column = s.is(2, "COLUMN");
        if s.is(2, "TYPE") || s.is(2, "DOMAIN") {
            let mut i = 3;
            let Some(key) = s.table_name(&mut i) else { return false };
            if !s.is(i, "IS") {
                return false;
            }
            let text = s.string(i + 1).map(str::to_owned);
            return match self.schema.types.get_mut(&key) {
                Some(t) => {
                    t.comment = text;
                    true
                }
                None => false,
            };
        }
        if !column && !s.is(2, "TABLE") {
            return false;
        }
        let mut i = 3;
        let parts = s.name_parts(&mut i);
        if !s.is(i, "IS") {
            return false;
        }
        let text = s.string(i + 1).map(str::to_owned);
        let (table_parts, col) = if column {
            match parts.split_last() {
                Some((c, rest)) if !rest.is_empty() => (rest.to_vec(), Some(c.clone())),
                _ => return false,
            }
        } else {
            (parts, None)
        };
        let Some(key) = s.key_of(table_parts) else { return false };
        // pg_dump writes `COMMENT ON COLUMN` for the columns of views as well, and comments
        // on partitions, which are not drawn.
        if self.views.contains(&key) || self.partitions.contains(&key) {
            return false;
        }
        let Some(table) = self.schema.table_mut(&key) else {
            self.problem(line, ProblemKind::UnknownTable, s.text(0, s.toks.len()));
            return true;
        };
        match col {
            None => table.comment = text,
            Some(c) => {
                if let Some(c) = column_of(s, table, &c) {
                    c.comment = text;
                }
            }
        }
        true
    }

    fn problem(&mut self, line: usize, kind: ProblemKind, text: String) {
        let mut text: String = text.chars().take(80).collect();
        if text.len() < 80 && text.ends_with(' ') {
            text.pop();
        }
        self.schema.problems.push(Problem { line, kind, text });
    }

    fn finish(mut self) -> Schema {
        // Partitions belong to their parent; older mysqldumps write a placeholder table for
        // each view and create the view later.
        self.schema.tables.retain(|k, _| !self.partitions.contains(k));
        self.schema.partitions = self.partitions.len();
        self.schema.tables.retain(|k, _| !self.views.contains(k));
        if self.schema.dialect == Dialect::Sqlite {
            let shadows = std::mem::take(&mut self.virtual_tables);
            self.schema.tables.retain(|k, _| !sqlite_own(&k.name, &shadows));
        }
        if self.schema.dialect.ignores_case() {
            spell_columns(&mut self.schema);
        }
        self.schema
    }
}

/// Whether SQLite made table `name` itself: `sqlite_sequence` and the like, or one that
/// stores a virtual table's data (`notes_content` of the search index `notes`).
fn sqlite_own(name: &str, virtual_tables: &[String]) -> bool {
    const PARTS: [&str; 12] = [
        "data", "idx", "content", "docsize", "config", "segments", "segdir", "stat", "node",
        "parent", "rowid", "chunks",
    ];
    let name = name.to_lowercase();
    name.starts_with("sqlite_")
        || name.rsplit_once('_').is_some_and(|(table, part)| {
            PARTS.contains(&part) && virtual_tables.iter().any(|v| v == table)
        })
}

/// Column `name` of `table`; in MySQL and SQLite, whose column names have no case, also one spelled
/// otherwise.
fn column_of<'t>(s: &Stmt, table: &'t mut Table, name: &str) -> Option<&'t mut Column> {
    let k = table.column_index(name, s.dialect.ignores_case())?;
    Some(&mut table.columns[k])
}

/// The names of columns in the keys, indexes and references of MySQL's and SQLite's tables as
/// the columns spell them (`PRIMARY KEY (ID)` for column `Id`), so that they compare equal.
fn spell_columns(schema: &mut Schema) {
    let names = |t: &Table| t.columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    let spelled = |names: &[String], n: &str| names.iter().find(|c| same_name(c, n)).cloned();
    // The columns of each reference's target, before the tables change.
    let targets: Vec<Vec<Option<Vec<String>>>> = schema
        .tables
        .values()
        .map(|t| {
            let target =
                |fk: &ForeignKey| schema.find(&fk.target).map(|k| names(&schema.tables[k]));
            t.foreign_keys.iter().map(target).collect()
        })
        .collect();
    for (t, targets) in schema.tables.values_mut().zip(targets) {
        let own = names(t);
        respell(t, |n| spelled(&own, n));
        for (fk, target) in t.foreign_keys.iter_mut().zip(targets) {
            for c in fk.target_columns.iter_mut() {
                if let Some(name) = target.as_deref().and_then(|names| spelled(names, c)) {
                    *c = name;
                }
            }
        }
    }
}

/// Each column name in `table`'s keys, indexes and references as `f` spells it anew (`None`
/// leaves it); a prefix length (`body(10)`) stays.
fn respell(table: &mut Table, f: impl Fn(&str) -> Option<String>) {
    let lists = std::iter::once(&mut table.primary_key)
        .chain(&mut table.uniques)
        .chain(table.indexes.iter_mut().map(|i| &mut i.columns))
        .chain(table.foreign_keys.iter_mut().map(|fk| &mut fk.columns));
    for name in lists.flatten() {
        let open = name.strip_suffix(')').and_then(|n| n.rfind('('));
        let (plain, prefix) = name.split_at(open.unwrap_or(name.len()));
        if let Some(new) = f(plain).map(|n| format!("{n}{prefix}")) {
            *name = new;
        }
    }
}

/// `MODIFY [COLUMN] name definition [FIRST | AFTER other]` in `a..b`, or `CHANGE [COLUMN] old
/// name definition …`, which renames the column as well: the column's new definition, where
/// it was unless the statement places it. False if the table has no such column.
fn redefine(s: &Stmt, a: usize, b: usize, table: &mut Table) -> bool {
    let mysql = s.dialect.is_mysql();
    let c = if s.is(a + 1, "COLUMN") { a + 2 } else { a + 1 };
    let Some(old) = s.ident(c).and_then(|n| table.column_index(&n, mysql)) else { return false };
    let change = s.is(a, "CHANGE");
    let c = if change { c + 1 } else { c };
    if !column(s, c, b, table) {
        return false;
    }
    let mut new = table.columns.pop().expect("a column was read");
    let old_name = table.columns.remove(old).name;
    if !change {
        // MODIFY keeps the name as it was.
        new.name = old_name;
    } else if new.name != old_name {
        let renamed = |n: &str| n == old_name || (mysql && same_name(n, &old_name));
        respell(table, |n| renamed(n).then(|| new.name.clone()));
    }
    new.not_null |= table.primary_key.contains(&new.name);
    let mut place = c;
    let at = loop {
        place = s.keyword_end(place, b);
        if place == b {
            break old;
        } else if s.is(place, "FIRST") {
            break 0;
        } else if s.is(place, "AFTER") {
            let after = s.ident(place + 1).and_then(|n| table.column_index(&n, mysql));
            break after.map_or(table.columns.len(), |k| k + 1);
        }
    };
    table.columns.insert(at.min(table.columns.len()), new);
    true
}

/// Whether `a..b` is a period of a temporal table (`PERIOD FOR SYSTEM_TIME (…)`), which has
/// no place in the model. A column may be called `period`: PostgreSQL does not reserve it.
fn is_period(s: &Stmt, a: usize, b: usize) -> bool {
    a + 1 < b && s.is(a, "PERIOD") && s.is(a + 1, "FOR")
}

/// A column definition in `a..b`; false if it has no name.
fn column(s: &Stmt, a: usize, b: usize, table: &mut Table) -> bool {
    let Some(name) = s.ident(a) else { return false };
    let mut col = Column { name, ..Column::default() };
    let tail = s.keyword_end(a, b);
    if tail > a + 1 {
        col.datatype = s.text(a + 1, tail);
    }
    let mut k = tail;
    let mut depth = 0usize;
    // After `REFERENCES`, `ON UPDATE` is the reference's action.
    let mut referenced = false;
    while k < b {
        if s.punct(k, b'(') {
            depth += 1;
        } else if s.punct(k, b')') {
            depth = depth.saturating_sub(1);
        }
        if depth > 0 {
            k += 1;
            continue;
        }
        if s.is(k, "NOT") && s.is(k + 1, "NULL") {
            col.not_null = true;
        } else if s.is(k, "PRIMARY") && s.is(k + 1, "KEY") {
            col.not_null = true;
            table.primary_key = vec![col.name.clone()];
        } else if s.is(k, "UNIQUE") {
            table.uniques.push(vec![col.name.clone()]);
        } else if s.is(k, "ON") && s.is(k + 1, "UPDATE") && !referenced {
            // MySQL: `ON UPDATE CURRENT_TIMESTAMP`.
            let end = s.keyword_end(k + 2, b);
            col.on_update = Some(s.text(k + 2, end)).filter(|t| !t.is_empty());
            k = end;
            continue;
        } else if s.is(k, "REFERENCES") {
            referenced = true;
            table.foreign_keys.extend(reference(s, k + 1, b, vec![col.name.clone()]));
        } else if s.is(k, "DEFAULT") && !["BY", "SET"].iter().any(|w| s.is(k.wrapping_sub(1), w)) {
            // Not `GENERATED BY DEFAULT` or a reference's `ON DELETE SET DEFAULT`.
            let end = s.keyword_end(k + 1, b);
            col.default = s.value(k + 1, end);
            if col.default.as_deref().is_some_and(is_sequence) {
                (col.default, col.auto_increment) = (None, true);
            }
        } else if s.is(k, "COMMENT") {
            col.comment = s.string(k + 1).map(str::to_owned);
        } else if s.is(k, "AS") && s.punct(k + 1, b'(') {
            let close = s.close(k + 1);
            col.generated = true;
            col.default = Some(s.text(k + 2, close));
            col.virtual_column = !s.is(close + 1, "STORED");
        } else if ["AUTO_INCREMENT", "AUTOINCREMENT", "IDENTITY"].iter().any(|w| s.is(k, w)) {
            col.auto_increment = true;
        } else if s.is(k, "CHECK") && s.punct(k + 1, b'(') {
            col.check = Some(s.inner(k + 1, s.close(k + 1)));
        }
        k += 1;
    }
    // PostgreSQL's `serial` is an integer with a sequence of its own.
    let serial = match col.datatype.to_ascii_lowercase().as_str() {
        "serial" | "serial4" => Some("integer"),
        "bigserial" | "serial8" => Some("bigint"),
        "smallserial" | "serial2" => Some("smallint"),
        _ => None,
    };
    if let Some(integer) = serial {
        (col.datatype, col.auto_increment) = (integer.to_owned(), true);
    }
    table.columns.push(col);
    true
}

/// A default that takes the next value of a sequence (`nextval('kunde_id_seq'::regclass)`).
pub(crate) fn is_sequence(default: &str) -> bool {
    default.trim_start().to_ascii_lowercase().starts_with("nextval(")
}

/// The reference of `columns` from `j`, after `REFERENCES`, in `..b`: `table [(columns)]
/// [ON DELETE …] [ON UPDATE …]`; none without a table name.
fn reference(s: &Stmt, mut j: usize, b: usize, columns: Vec<String>) -> Option<ForeignKey> {
    let target = s.table_name(&mut j)?;
    let target_columns =
        if s.punct(j, b'(') { s.ident_list(j, false).unwrap_or_default() } else { vec![] };
    let (on_delete, on_update) = actions(s, j, b);
    Some(ForeignKey { columns, target, target_columns, on_delete, on_update })
}

/// `ON DELETE …` and `ON UPDATE …` of a reference, in `from..to`.
fn actions(s: &Stmt, from: usize, to: usize) -> (Option<ErAction>, Option<ErAction>) {
    let mut out = (None, None);
    for k in from..to {
        if !s.is(k, "ON") {
            continue;
        }
        let one = s.word(k + 2).and_then(|a| a.parse().ok());
        let two =
            s.word(k + 2).zip(s.word(k + 3)).and_then(|(a, b)| format!("{a} {b}").parse().ok());
        let Some(action) = two.or(one) else { continue };
        if s.is(k + 1, "DELETE") {
            out.0 = Some(action);
        } else if s.is(k + 1, "UPDATE") {
            out.1 = Some(action);
        }
    }
    out
}

/// A key or reference in `a..b`. True if read or not needed (indexes, checks).
fn constraint(s: &Stmt, a: usize, b: usize, table: &mut Table) -> bool {
    let mut i = a;
    if s.is(i, "CONSTRAINT") {
        i += 1;
        if !CONSTRAINT_START.iter().any(|k| s.is(i, k)) {
            i += 1;
        }
    }
    let first_paren = |from: usize| (from..b).find(|&k| s.punct(k, b'('));
    if s.is(i, "PRIMARY") && s.is(i + 1, "KEY") {
        let Some(open) = first_paren(i + 2) else { return false };
        let Some(cols) = s.ident_list(open, false) else { return false };
        // SQLite: `PRIMARY KEY (id AUTOINCREMENT)`, as DB Browser for SQLite writes it.
        let counted = (open..s.close(open)).any(|k| s.is(k, "AUTOINCREMENT"));
        // Key columns are NOT NULL without saying so.
        for c in &cols {
            if let Some(c) = column_of(s, table, c) {
                c.not_null = true;
                c.auto_increment |= counted;
            }
        }
        table.primary_key = cols;
        return true;
    }
    if s.is(i, "UNIQUE") {
        let Some(cols) = first_paren(i + 1).and_then(|p| s.ident_list(p, true)) else {
            return false;
        };
        table.uniques.push(cols);
        return true;
    }
    if s.is(i, "FOREIGN") && s.is(i + 1, "KEY") {
        let Some(open) = first_paren(i + 2) else { return false };
        let Some(columns) = s.ident_list(open, false) else { return false };
        let j = s.close(open) + 1;
        if !s.is(j, "REFERENCES") {
            return false;
        }
        let Some(reference) = reference(s, j + 1, b, columns) else { return false };
        table.foreign_keys.push(reference);
        return true;
    }
    if s.is(i, "CHECK") {
        let Some(open) = first_paren(i + 1) else { return false };
        table.checks.push(s.inner(open, s.close(open)));
        return true;
    }
    if s.is(i, "KEY") || s.is(i, "INDEX") {
        // MySQL: `KEY name (columns)`; one on an expression is not read.
        let Some(open) = first_paren(i + 1) else { return false };
        let name = (i + 1..open).find_map(|k| s.ident(k)).unwrap_or_default();
        if let Some(columns) = s.ident_list(open, true) {
            table.indexes.push(Index { name, columns });
        }
        return true;
    }
    ["FULLTEXT", "SPATIAL", "EXCLUDE"].iter().any(|k| s.is(i, k))
}

/// Words that start a constraint in a table's list (instead of a column).
const CONSTRAINT_START: [&str; 10] = [
    "CONSTRAINT",
    "PRIMARY",
    "UNIQUE",
    "FOREIGN",
    "KEY",
    "INDEX",
    "FULLTEXT",
    "SPATIAL",
    "CHECK",
    "EXCLUDE",
];

/// Words after a column's type that end it (and a default); MySQL's `FIRST` and `AFTER` place
/// a column in `ALTER TABLE`.
const COLUMN_KEYWORDS: [&str; 25] = [
    "FIRST",
    "AFTER",
    "NOT",
    "NULL",
    "DEFAULT",
    "PRIMARY",
    "UNIQUE",
    "REFERENCES",
    "CHECK",
    "COLLATE",
    "COMMENT",
    "AUTO_INCREMENT",
    "AUTOINCREMENT",
    "GENERATED",
    "CONSTRAINT",
    "CHARSET",
    "SRID",
    "INVISIBLE",
    "VISIBLE",
    "STORAGE",
    "COLUMN_FORMAT",
    "ENGINE_ATTRIBUTE",
    "SECONDARY_ENGINE_ATTRIBUTE",
    "IDENTITY",
    "KEY",
];

/// The first words of a statement in upper case, as long as only spaces separate them.
fn head_words(text: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while out.len() < 4 && i < text.len() {
        let start = i;
        while i < text.len() && (text[i].is_ascii_alphanumeric() || text[i] == b'_') {
            i += 1;
        }
        if i == start {
            break;
        }
        out.push(String::from_utf8_lossy(&text[start..i]).to_ascii_uppercase());
        if i >= text.len() || !text[i].is_ascii_whitespace() {
            break;
        }
        while i < text.len() && text[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    out
}

/// UTF-8, or else Windows-1252 (owned then).
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()),
    }
}

// -------------------------------------------------------------------------------------------
// Tokens

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Word,
    /// A quoted name, without its quotes.
    Quoted(String),
    /// A string literal's value.
    Str(String),
    Number,
    Punct(u8),
}

#[derive(Clone, PartialEq, Debug)]
struct Token {
    tok: Tok,
    start: usize,
    end: usize,
}

fn lex(src: &str, dialect: Dialect) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let word_byte = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80;
    while i < b.len() {
        let c = b[i];
        let start = i;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            while i < b.len() && word_byte(b[i]) {
                i += 1;
            }
            out.push(Token { tok: Tok::Word, start, end: i });
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            out.push(Token { tok: Tok::Number, start, end: i });
            continue;
        }
        let tok = match c {
            // Where strings and quoted names end is the splitter's to say.
            _ if opens_quote(c, dialect) => {
                let end = quoted_end(b, i, dialect);
                let value = unquote(&src[i..end], backslash_escapes(b, i, dialect));
                i = end;
                if c == b'\'' || (c == b'"' && dialect.is_mysql()) {
                    Tok::Str(value)
                } else {
                    Tok::Quoted(value)
                }
            }
            b'$' if dialect == Dialect::Postgres => match dollar_quoted(b, i) {
                Some((body, end)) => {
                    i = end;
                    Tok::Str(src[body].to_owned())
                }
                None => {
                    i += 1;
                    Tok::Punct(c)
                }
            },
            _ => {
                i += 1;
                Tok::Punct(c)
            }
        };
        out.push(Token { tok, start, end: i });
    }
    out
}

/// The value of the string or quoted name `quoted`, from its opening quote to its end:
/// doubled quotes as one, and backslash escapes read if `escapes`.
fn unquote(quoted: &str, escapes: bool) -> String {
    let mut chars = quoted.chars();
    let q = match chars.next().expect("an opening quote") {
        '[' => ']',
        q => q,
    };
    let mut chars = chars.peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if escapes && c == '\\' {
            out.push(match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('0') => '\0',
                Some('Z') => '\x1a',
                Some('b') => '\x08',
                Some(other) => other,
                None => '\\',
            });
        } else if c != q {
            out.push(c);
        } else if chars.next_if_eq(&q).is_some() {
            out.push(q);
        } else {
            break;
        }
    }
    out
}

/// A statement's tokens with what the parser asks of them.
struct Stmt<'a> {
    src: &'a str,
    toks: Vec<Token>,
    dialect: Dialect,
    database: Option<&'a str>,
}

impl<'a> Stmt<'a> {
    /// `database`: the dump's database, so far as it is known (MySQL).
    fn new(src: &'a str, dialect: Dialect, database: Option<&'a str>) -> Self {
        Self { src, toks: lex(src, dialect), dialect, database }
    }

    /// Whether the part at `i` of a table's list is a key, index or check rather than a
    /// column. `KEY`, `INDEX`, `FULLTEXT` and `SPATIAL` are reserved in MySQL only; in
    /// PostgreSQL `key text` is a column. `EXCLUDE` is a constraint only with `USING` or `(`.
    fn starts_constraint(&self, i: usize) -> bool {
        let always = ["CONSTRAINT", "PRIMARY", "UNIQUE", "FOREIGN", "CHECK"];
        let mysql = ["KEY", "INDEX", "FULLTEXT", "SPATIAL"];
        always.iter().any(|k| self.is(i, k))
            || (self.dialect.is_mysql() && mysql.iter().any(|k| self.is(i, k)))
            || (self.is(i, "EXCLUDE") && (self.is(i + 1, "USING") || self.punct(i + 1, b'(')))
    }

    fn word(&self, i: usize) -> Option<&str> {
        let t = self.toks.get(i)?;
        (t.tok == Tok::Word).then(|| &self.src[t.start..t.end])
    }

    fn is(&self, i: usize, keyword: &str) -> bool {
        self.word(i).is_some_and(|w| w.eq_ignore_ascii_case(keyword))
    }

    fn punct(&self, i: usize, c: u8) -> bool {
        self.toks.get(i).is_some_and(|t| t.tok == Tok::Punct(c))
    }

    fn string(&self, i: usize) -> Option<&str> {
        match &self.toks.get(i)?.tok {
            Tok::Str(s) => Some(s),
            _ => None,
        }
    }

    /// A name: unquoted (PostgreSQL folds it to lower case) or quoted. SQLite takes one in
    /// single quotes as well.
    fn ident(&self, i: usize) -> Option<String> {
        match &self.toks.get(i)?.tok {
            Tok::Word => {
                let w = self.word(i)?;
                Some(if self.dialect.ignores_case() { w.to_owned() } else { w.to_lowercase() })
            }
            Tok::Quoted(s) => Some(s.clone()),
            Tok::Str(s) if self.dialect == Dialect::Sqlite => Some(s.clone()),
            _ => None,
        }
    }

    /// `a.b.c` from `i`; moves `i` past it.
    fn name_parts(&self, i: &mut usize) -> Vec<String> {
        let mut parts = Vec::new();
        let Some(first) = self.ident(*i) else { return parts };
        parts.push(first);
        *i += 1;
        while self.punct(*i, b'.')
            && let Some(next) = self.ident(*i + 1)
        {
            parts.push(next);
            *i += 2;
        }
        parts
    }

    fn key_of(&self, mut parts: Vec<String>) -> Option<TableKey> {
        let name = parts.pop()?;
        if self.dialect == Dialect::Sqlite {
            // One database without schemas: what may stand in front is `main` or `temp`.
            return Some(TableKey::new("", name));
        }
        Some(if self.dialect.is_mysql() {
            // A dump holds one database: its own name in front is left out, another one
            // stays (a reference into another database is not in the dump).
            match parts.pop() {
                Some(db) if self.database.is_some_and(|own| !own.eq_ignore_ascii_case(&db)) => {
                    TableKey::new(db, name)
                }
                _ => TableKey::new("", name),
            }
        } else {
            TableKey::new(parts.pop().unwrap_or_else(|| "public".to_owned()), name)
        })
    }

    fn table_name(&self, i: &mut usize) -> Option<TableKey> {
        let parts = self.name_parts(i);
        self.key_of(parts)
    }

    /// The `)` that closes the `(` at `open` (or the end).
    fn close(&self, open: usize) -> usize {
        let mut depth = 0usize;
        for k in open..self.toks.len() {
            if self.punct(k, b'(') {
                depth += 1;
            } else if self.punct(k, b')') {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
        }
        self.toks.len()
    }

    /// What the parentheses `open..close` hold, without parentheses around all of it
    /// (`((a > 0))` → `a > 0`), on one line.
    fn inner(&self, mut open: usize, mut close: usize) -> String {
        while self.punct(open + 1, b'(') && self.close(open + 1) + 1 == close {
            open += 1;
            close -= 1;
        }
        self.text(open + 1, close)
    }

    /// The parts of `from..to` between commas outside parentheses.
    fn commas(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let (mut depth, mut start) = (0usize, from);
        for k in from..to {
            if self.punct(k, b'(') {
                depth += 1;
            } else if self.punct(k, b')') {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && self.punct(k, b',') {
                out.push((start, k));
                start = k + 1;
            }
        }
        out.push((start, to));
        out
    }

    /// Where a column's type or default that starts at `from` ends, before `to`: at the first
    /// column keyword after `from` outside parentheses, or at `to`.
    fn keyword_end(&self, from: usize, to: usize) -> usize {
        let mut depth = 0i32;
        for k in from..to {
            if k > from && depth <= 0 && self.column_keyword(k) {
                return k;
            }
            if self.punct(k, b'(') {
                depth += 1;
            } else if self.punct(k, b')') {
                depth -= 1;
            }
        }
        to
    }

    fn column_keyword(&self, k: usize) -> bool {
        COLUMN_KEYWORDS.iter().any(|w| self.is(k, w))
            || (self.is(k, "CHARACTER") && self.is(k + 1, "SET"))
            || (self.is(k, "ON") && self.is(k + 1, "UPDATE"))
            || (self.is(k, "AS") && self.punct(k + 1, b'('))
    }

    /// The names in the parentheses at `open`; `None` if one is an expression. Sort orders
    /// and operator classes are left out, and so are prefix lengths (`email(10)`) unless
    /// `prefixes` keeps them (as `email(10)`, for indexes and unique keys).
    fn ident_list(&self, open: usize, prefixes: bool) -> Option<Vec<String>> {
        let close = self.close(open);
        let mut out = Vec::new();
        for (a, b) in self.commas(open + 1, close) {
            if a == b {
                continue;
            }
            let mut name = self.ident(a)?;
            let rest_ok = (a + 1..b).all(|k| {
                self.punct(k, b'(')
                    || self.punct(k, b')')
                    || matches!(self.toks[k].tok, Tok::Number | Tok::Word)
            });
            let prefix = self.punct(a + 1, b'(');
            if !rest_ok || prefix && !self.toks.get(a + 2).is_some_and(|t| t.tok == Tok::Number) {
                return None;
            }
            if prefix && prefixes {
                let length = &self.toks[a + 2];
                name = format!("{name}({})", &self.src[length.start..length.end]);
            }
            out.push(name);
        }
        Some(out)
    }

    /// The source of `from..to` with runs of white space as one space.
    fn text(&self, from: usize, to: usize) -> String {
        if from >= to || from >= self.toks.len() {
            return String::new();
        }
        let to = to.min(self.toks.len());
        let raw = &self.src[self.toks[from].start..self.toks[to - 1].end];
        raw.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// A default: a string as an SQL string in single quotes, doubled quotes and no
    /// backslash escapes (`'it''s'`, also from one with an introducer such as `_utf8mb4` or
    /// `E`, or with a cast after it), `None` for `NULL`, else the expression as written
    /// (MySQL's bit and hex literals `b'0'` and `x'ff'` too).
    fn value(&self, from: usize, to: usize) -> Option<String> {
        if from >= to {
            return None;
        }
        if self.is(from, "NULL") && to == from + 1 {
            return None;
        }
        let bits = ["b", "x"].iter().any(|w| self.is(from, w))
            && self.toks.get(from + 1).is_some_and(|t| t.start == self.toks[from].end);
        let at = if self.word(from).is_some() && self.string(from + 1).is_some() && !bits {
            from + 1
        } else {
            from
        };
        if let Some(s) = self.string(at) {
            let cast = self.punct(at + 1, b':') && self.punct(at + 2, b':');
            if at + 1 == to || cast {
                return Some(format!("'{}'", s.replace('\'', "''")));
            }
        }
        // SQLite reads a default in double quotes, which cannot be a column, as a string.
        if self.dialect == Dialect::Sqlite
            && to == from + 1
            && let Some(Tok::Quoted(s)) = self.toks.get(from).map(|t| &t.tok)
        {
            return Some(format!("'{}'", s.replace('\'', "''")));
        }
        Some(self.text(from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn table<'a>(s: &'a Schema, schema: &str, name: &str) -> &'a Table {
        &s.tables[&TableKey::new(schema, name)]
    }

    #[test]
    fn sqlite_tables_with_their_spellings() {
        let sql = "CREATE TABLE main.[a b] ('id' INTEGER PRIMARY KEY ASC AUTOINCREMENT, `x` text \
                   DEFAULT \"it's\", any, n integer NOT NULL ON CONFLICT FAIL DEFAULT 3);\n\
                   CREATE TABLE c (\"Id\" integer, a_id integer REFERENCES \"A B\", key text, \
                   PRIMARY KEY (id AUTOINCREMENT));\n\
                   CREATE UNIQUE INDEX u ON c (KEY COLLATE NOCASE) WHERE key > '';\n\
                   CREATE INDEX i ON c (KEY DESC);\n\
                   CREATE VIRTUAL TABLE Find USING fts5(x);\nCREATE TABLE 'Find_data'(id int);\n\
                   CREATE TABLE sqlite_sequence(name,seq);";
        let s = parse(sql.as_bytes(), Dialect::Sqlite);
        assert_eq!(s.problems, []);
        assert_eq!(s.tables.len(), 2);
        let a = table(&s, "", "a b");
        let types: Vec<_> = a.columns.iter().map(|c| c.datatype.as_str()).collect();
        assert_eq!(types, ["INTEGER", "text", "", "integer"]);
        assert!(a.columns[0].auto_increment);
        assert_eq!(a.primary_key, ["id"]);
        assert_eq!(a.columns[1].default.as_deref(), Some("'it''s'"));
        assert_eq!(a.columns[3].default.as_deref(), Some("3"));
        let c = table(&s, "", "c");
        // Columns are found without regard to case and keep their own spelling.
        assert_eq!(c.primary_key, ["Id"]);
        assert!(c.columns[0].auto_increment && c.columns[0].not_null);
        assert_eq!(s.find(&c.foreign_keys[0].target), Some(&TableKey::new("", "a b")));
        assert_eq!(c.columns[2].name, "key");
        // A partial index makes nothing unique.
        assert_eq!(c.uniques, Vec::<Vec<String>>::new());
        assert_eq!(c.indexes[0].columns, ["key"]);
    }

    #[test]
    fn mysql_tables_with_inline_keys() {
        let sql = "CREATE TABLE `gate` (\n  `flughafen_id` int NOT NULL,\n  `nummer` varchar(8) \
                   CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'A1' COMMENT 'Gate, \
                   z. B. ''B12''',\n  `pos` geometry  SRID 0 ,\n  `art` enum('a,b','c') DEFAULT \
                   NULL,\n  `dauer` int GENERATED ALWAYS AS (timestampdiff(MINUTE,`a`,`b`)) \
                   VIRTUAL,\n  PRIMARY KEY (`flughafen_id`,`nummer`),\n  UNIQUE KEY `u` \
                   (`nummer`(4)),\n  KEY `fk` (`flughafen_id`),\n  CONSTRAINT `fk_gate` FOREIGN \
                   KEY (`flughafen_id`) REFERENCES `flughafen` (`id`) ON DELETE CASCADE\n) \
                   ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Gates';";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.problems, []);
        let t = table(&s, "", "gate");
        let cols: Vec<_> = t.columns.iter().map(|c| c.datatype.as_str()).collect();
        assert_eq!(cols, ["int", "varchar(8)", "geometry", "enum('a,b','c')", "int"]);
        assert_eq!(t.columns[1].default.as_deref(), Some("'A1'"));
        assert_eq!(t.columns[1].comment.as_deref(), Some("Gate, z. B. 'B12'"));
        assert!(t.columns[1].not_null && !t.columns[2].not_null);
        assert_eq!(t.columns[3].default, None);
        assert!(t.columns[4].generated && !t.columns[0].generated);
        assert!(t.columns[4].virtual_column);
        assert_eq!(t.primary_key, ["flughafen_id", "nummer"]);
        assert_eq!(t.uniques, [vec!["nummer(4)".to_owned()]]);
        assert_eq!(
            t.foreign_keys,
            [ForeignKey {
                columns: vec!["flughafen_id".into()],
                target: TableKey::new("", "flughafen"),
                target_columns: vec!["id".into()],
                on_delete: Some(ErAction::Cascade),
                on_update: None,
            }]
        );
        assert_eq!(t.comment.as_deref(), Some("Gates"));
    }

    #[test]
    fn postgres_tables_keys_by_alter_and_comments() {
        let sql = "CREATE TABLE public.flug (\n    id integer NOT NULL,\n    preis numeric(8,2) \
                   DEFAULT 0.00,\n    status public.ticket_status DEFAULT \
                   'reserviert'::public.ticket_status NOT NULL,\n    start_zeit timestamp without \
                   time zone,\n    dauer_min integer GENERATED ALWAYS AS (1) STORED,\n    n \
                   integer GENERATED BY DEFAULT AS IDENTITY,\n    CONSTRAINT c CHECK ((preis > \
                   (0)::numeric))\n);\nCREATE TABLE fracht.\"Fracht Stück\" (\"Sendungs Nr\" \
                   integer, flug_id integer);\nALTER TABLE ONLY public.flug ADD CONSTRAINT \
                   flug_pkey PRIMARY KEY (id);\nALTER TABLE ONLY fracht.\"Fracht Stück\"\n    ADD \
                   CONSTRAINT fk FOREIGN KEY (flug_id) REFERENCES public.flug(id) ON DELETE SET \
                   NULL;\nALTER TABLE public.flug OWNER TO x;\nCREATE UNIQUE INDEX u ON ONLY \
                   public.flug USING btree (start_zeit);\nCREATE UNIQUE INDEX v ON public.flug \
                   (lower(status));\nCOMMENT ON TABLE public.flug IS 'Ein Flug';\nCOMMENT ON \
                   COLUMN fracht.\"Fracht Stück\".\"Sendungs Nr\" IS 'Nr.';\n";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        assert_eq!(s.problems, []);
        let f = table(&s, "public", "flug");
        assert_eq!(f.columns[1].datatype, "numeric(8,2)");
        assert_eq!(f.columns[1].default.as_deref(), Some("0.00"));
        assert_eq!(f.columns[2].default.as_deref(), Some("'reserviert'"));
        assert!(f.columns[2].not_null);
        assert_eq!(f.columns[3].datatype, "timestamp without time zone");
        assert!(f.columns[4].generated && !f.columns[5].generated);
        assert!(!f.columns[4].virtual_column);
        // An identity column has no default.
        assert!(f.columns[5].auto_increment && f.columns[5].default.is_none());
        assert_eq!(f.columns.len(), 6);
        assert_eq!(f.primary_key, ["id"]);
        assert_eq!(f.uniques, [vec!["start_zeit".to_owned()]]);
        assert_eq!(f.comment.as_deref(), Some("Ein Flug"));
        let fs = table(&s, "fracht", "Fracht Stück");
        assert_eq!(fs.foreign_keys[0].target, TableKey::new("public", "flug"));
        assert_eq!(fs.foreign_keys[0].on_delete, Some(ErAction::SetNull));
        assert_eq!(fs.columns[0].comment.as_deref(), Some("Nr."));
        assert_eq!(s.skipped.get("ALTER TABLE"), Some(&1));
        assert_eq!(s.skipped.get("CREATE UNIQUE"), Some(&1));
        assert_eq!(s.schemas(), ["public", "fracht"]);
    }

    #[test]
    fn counted_columns_and_referential_actions() {
        let sql = "CREATE TABLE a (id int NOT NULL AUTO_INCREMENT, b int REFERENCES b (id) ON \
                   UPDATE CASCADE ON DELETE NO ACTION, PRIMARY KEY (id));";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let a = table(&s, "", "a");
        assert!(a.columns[0].auto_increment && !a.columns[1].auto_increment);
        let fk = &a.foreign_keys[0];
        assert_eq!(
            (fk.on_delete, fk.on_update),
            (Some(ErAction::NoAction), Some(ErAction::Cascade))
        );
        let sql = "CREATE TABLE public.k (id integer NOT NULL, n bigserial, m integer DEFAULT \
                   nextval('m_seq'::regclass), x integer);\nALTER TABLE public.k ALTER COLUMN id \
                   ADD GENERATED BY DEFAULT AS IDENTITY (\n    SEQUENCE NAME public.k_id_seq\n    \
                   START WITH 1\n);\nALTER TABLE ONLY public.k ALTER COLUMN x SET DEFAULT \
                   nextval('public.k_x_seq'::regclass);\n";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        assert_eq!(s.problems, []);
        let k = table(&s, "public", "k");
        let counted: Vec<bool> = k.columns.iter().map(|c| c.auto_increment).collect();
        assert_eq!(counted, [true, true, true, true]);
        assert_eq!(k.columns[1].datatype, "bigint");
        assert_eq!(k.columns[2].default, None);
        assert_eq!(s.skipped.get("ALTER TABLE"), None);
    }

    #[test]
    fn domains_enumerations_checks_and_indexes() {
        let sql = r#"CREATE DOMAIN public.email_t AS character varying(120) NOT NULL
	CONSTRAINT email_t_check CHECK (((VALUE)::text ~~ '%@%'::text));
CREATE TYPE public.ticket_status AS ENUM (
    'reserviert',
    'bezahlt'
);
CREATE TYPE public.pair AS (a integer, b integer);
COMMENT ON TYPE public.ticket_status IS 'Stand';
CREATE TABLE public.flugzeug (
    sitze smallint NOT NULL CHECK (sitze > 0),
    CONSTRAINT flugzeug_sitze_check CHECK ((sitze < 1000))
);
CREATE INDEX ix_sitze ON public.flugzeug USING btree (sitze);
CREATE INDEX ix_lower ON public.flugzeug (lower(sitze));
"#;
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        assert_eq!(s.problems, []);
        let email = &s.types[&TableKey::new("public", "email_t")];
        assert_eq!(email.datatype, "character varying(120)");
        assert!(email.not_null);
        assert_eq!(email.check.as_deref(), Some("(VALUE)::text ~~ '%@%'::text"));
        let status = &s.types[&TableKey::new("public", "ticket_status")];
        assert_eq!(status.values, ["reserviert", "bezahlt"]);
        assert_eq!(status.comment.as_deref(), Some("Stand"));
        assert_eq!(s.types.len(), 2, "composite types are not read");
        let f = table(&s, "public", "flugzeug");
        assert_eq!(f.columns[0].check.as_deref(), Some("sitze > 0"));
        assert_eq!(f.checks, ["sitze < 1000"]);
        let ix = Index { name: "ix_sitze".into(), columns: vec!["sitze".into()] };
        assert_eq!(f.indexes, [ix]);
        let sql = "CREATE TABLE t (a int, b int, KEY ix_ab (a,b), UNIQUE KEY u (b), \
                   CONSTRAINT c CHECK ((`a` > `b`)));";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let t = table(&s, "", "t");
        assert_eq!(t.indexes[0].columns, ["a", "b"]);
        assert_eq!(t.uniques, [vec!["b".to_owned()]]);
        assert_eq!(t.checks, ["`a` > `b`"]);
    }

    #[test]
    fn inline_references_partitions_and_view_placeholders() {
        let sql = "CREATE TABLE p (id int PRIMARY KEY, t int NOT NULL REFERENCES t (id));\n\
                   CREATE TABLE public.pay (id int) PARTITION BY RANGE (id);\n\
                   CREATE TABLE public.pay_1 (id int);\n\
                   ALTER TABLE ONLY public.pay ATTACH PARTITION public.pay_1 FOR VALUES FROM (1) TO (2);\n\
                   CREATE TABLE public.pay_2 PARTITION OF public.pay FOR VALUES FROM (2) TO (3);\n\
                   CREATE TABLE v (a int);\nCREATE VIEW public.v AS SELECT 1;";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        let keys: Vec<_> = s.tables.keys().map(|k| k.to_string()).collect();
        assert_eq!(keys, ["p", "pay"]);
        assert_eq!(s.partitions, 2);
        let p = table(&s, "public", "p");
        assert_eq!(p.primary_key, ["id"]);
        assert_eq!(p.foreign_keys[0].target, TableKey::new("public", "t"));
    }

    #[test]
    fn key_and_index_are_column_names_in_postgresql() {
        let sql = "CREATE TABLE public.settings (id integer NOT NULL, key text NOT NULL, \
                   index integer, value text, EXCLUDE USING gist (id WITH =));";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        let cols: Vec<_> =
            table(&s, "public", "settings").columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(cols, ["id", "key", "index", "value"]);
        assert_eq!(s.problems, []);
    }

    #[test]
    fn period_is_a_column_name_unless_it_is_a_period_for() {
        let sql = "CREATE TABLE public.invoice (id integer NOT NULL, period text);";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        let cols: Vec<_> =
            table(&s, "public", "invoice").columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(cols, ["id", "period"]);
        let sql = "CREATE TABLE t (id int, s datetime(6), e datetime(6), \
                   PERIOD FOR SYSTEM_TIME (s, e));";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.tables.values().next().unwrap().columns.len(), 3);
        assert_eq!(s.problems, []);
    }

    #[test]
    fn primary_key_columns_are_not_null() {
        let sql = "CREATE TABLE w (p_id int, nr int, x int, PRIMARY KEY (p_id, nr));";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let nn: Vec<_> = table(&s, "", "w").columns.iter().map(|c| c.not_null).collect();
        assert_eq!(nn, [true, true, false]);
    }

    #[test]
    fn references_into_another_mysql_database_keep_it() {
        let sql = "-- Host: x    Database: shop\nCREATE TABLE `users` (id int);\n\
                   CREATE TABLE `orders` (id int, u int, a int, \
                   FOREIGN KEY (u) REFERENCES `auth`.`users` (id), \
                   FOREIGN KEY (a) REFERENCES `shop`.`users` (id));";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let targets: Vec<_> =
            table(&s, "", "orders").foreign_keys.iter().map(|f| f.target.to_string()).collect();
        assert_eq!(targets, ["auth.users", "users"]);
    }

    #[test]
    fn the_database_name_and_what_is_skipped() {
        let sql = "CREATE DATABASE /*!32312 IF NOT EXISTS*/ `shop`;\nUSE `other`;\nSET @a = 1;\n\
                   INSERT INTO `x` VALUES (1);\nINSERT INTO `x` VALUES (2);\nLOCK TABLES `x` WRITE;";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.database.as_deref(), Some("shop"));
        let skipped: Vec<_> = s.skipped.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(
            skipped,
            ["CREATE DATABASE=1", "INSERT INTO=2", "LOCK TABLES=1", "SET=1", "USE=1"]
        );
    }

    #[test]
    fn what_cannot_be_read_costs_only_itself() {
        let sql = "CREATE TABLE a (id int, FOREIGN KEY (id), 'x' int);\nCREATE TABLE b (id int);\n\
                   ALTER TABLE c ADD PRIMARY KEY (id);";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.tables.len(), 2);
        let kinds: Vec<_> = s.problems.iter().map(|p| (p.line, p.kind)).collect();
        assert_eq!(
            kinds,
            [
                (1, ProblemKind::Constraint),
                (1, ProblemKind::Column),
                (3, ProblemKind::UnknownTable)
            ]
        );
    }

    #[test]
    fn statements_that_are_not_utf8_are_read_as_windows_1252() {
        let sql = b"CREATE TABLE `Stra\xdfe` (`gr\xf6\xdfe` int);";
        let s = parse(sql, Dialect::MySql);
        assert_eq!(table(&s, "", "Straße").columns[0].name, "größe");
        assert_eq!(s.recoded, [1]);
    }

    #[test]
    fn defaults_keep_their_quotes_and_on_update() {
        let sql = "CREATE TABLE t (a varchar(9) DEFAULT '(none)', b varchar(9) DEFAULT 'it''s', \
                   c varchar(9) DEFAULT (_utf8mb4'x'), d bit(1) DEFAULT b'0', e timestamp NOT NULL \
                   DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP, f datetime(3) NULL \
                   ON UPDATE CURRENT_TIMESTAMP(3) COMMENT 'x', g int REFERENCES u (id) ON UPDATE \
                   CASCADE, h varchar(9) DEFAULT _utf8mb4'y');";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.problems, []);
        let t = table(&s, "", "t");
        let defaults: Vec<_> = t.columns.iter().map(|c| c.default.as_deref()).collect();
        assert_eq!(
            defaults,
            [
                Some("'(none)'"),
                Some("'it''s'"),
                Some("(_utf8mb4'x')"),
                Some("b'0'"),
                Some("CURRENT_TIMESTAMP"),
                None,
                None,
                Some("'y'")
            ]
        );
        let on_update: Vec<_> = t.columns.iter().map(|c| c.on_update.as_deref()).collect();
        let now = Some("CURRENT_TIMESTAMP");
        assert_eq!(
            on_update,
            [None, None, None, None, now, Some("CURRENT_TIMESTAMP(3)"), None, None]
        );
        assert_eq!(t.columns[5].comment.as_deref(), Some("x"));
        assert_eq!(t.foreign_keys[0].on_update, Some(ErAction::Cascade));
        let sql = "CREATE TABLE public.t (a text DEFAULT 'infinity'::text, b text[] DEFAULT \
                   ARRAY[]::text[], c text DEFAULT E'a\\'b');";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        let defaults: Vec<_> =
            table(&s, "public", "t").columns.iter().map(|c| c.default.clone()).collect();
        let expected = ["'infinity'", "ARRAY[]::text[]", "'a''b'"].map(|d| Some(d.to_owned()));
        assert_eq!(defaults, expected);
    }

    #[test]
    fn prefix_lengths_stay_with_indexes_and_unique_keys() {
        let sql = "CREATE TABLE t (id int, body text, PRIMARY KEY (id), UNIQUE KEY u (body(50)), \
                   KEY ix (body(100), id));\nCREATE INDEX ix2 ON t (body(20));";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let t = table(&s, "", "t");
        assert_eq!(t.uniques, [vec!["body(50)".to_owned()]]);
        let indexes: Vec<_> = t.indexes.iter().map(|i| i.columns.join(",")).collect();
        assert_eq!(indexes, ["body(100),id", "body(20)"]);
    }

    #[test]
    fn comments_on_the_columns_of_views_are_skipped() {
        let sql = "CREATE TABLE public.a (id integer);\nCREATE VIEW public.v AS SELECT id FROM \
                   public.a;\nCOMMENT ON COLUMN public.v.id IS 'x';\nCOMMENT ON COLUMN public.a.id \
                   IS 'y';";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        assert_eq!(s.problems, []);
        assert_eq!(s.skipped.get("COMMENT ON"), Some(&1));
        assert_eq!(table(&s, "public", "a").columns[0].comment.as_deref(), Some("y"));
    }

    #[test]
    fn mysql_matches_column_names_without_case() {
        let sql = "CREATE TABLE k (id int, PRIMARY KEY (id));\nCREATE TABLE t (Id int, Kunde_Id \
                   int, Body text, PRIMARY KEY (ID), UNIQUE KEY u (body(10)), KEY ix (KUNDE_id), \
                   FOREIGN KEY (KUNDE_ID) REFERENCES k (ID));\nALTER TABLE t MODIFY ID int NOT \
                   NULL AUTO_INCREMENT;";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.problems, []);
        let t = table(&s, "", "t");
        assert!(t.columns[0].not_null && t.columns[0].auto_increment);
        assert_eq!(t.primary_key, ["Id"]);
        assert_eq!(t.uniques, [vec!["Body(10)".to_owned()]]);
        assert_eq!(t.indexes[0].columns, ["Kunde_Id"]);
        assert_eq!(t.foreign_keys[0].columns, ["Kunde_Id"]);
        assert_eq!(t.foreign_keys[0].target_columns, ["id"]);
    }

    #[test]
    fn statements_about_partitions_are_skipped() {
        let sql = "CREATE TABLE public.pay (id int) PARTITION BY RANGE (id);\n\
                   CREATE TABLE public.p2 PARTITION OF public.pay FOR VALUES FROM (2) TO (3);\n\
                   ALTER TABLE ONLY public.p2 ADD CONSTRAINT p2_pkey PRIMARY KEY (id);\n\
                   COMMENT ON TABLE public.p2 IS 'x';\nCOMMENT ON COLUMN public.p2.id IS 'y';";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        assert_eq!(s.problems, []);
        assert_eq!(s.tables.len(), 1);
        assert_eq!(table(&s, "public", "pay").comment, None);
    }

    #[test]
    fn comments_of_partitions_are_not_the_tables() {
        // As mysqldump writes a partitioned table.
        let sql = "CREATE TABLE `a` (\n  `id` int NOT NULL\n) ENGINE=InnoDB DEFAULT \
                   CHARSET=utf8mb4\n/*!50100 PARTITION BY RANGE (`id`)\n(PARTITION p0 VALUES \
                   LESS THAN (10) COMMENT = 'old' ENGINE = InnoDB,\n PARTITION p1 VALUES LESS \
                   THAN MAXVALUE ENGINE = InnoDB) */;\nCREATE TABLE `b` (\n  `id` int NOT NULL\n) \
                   ENGINE=InnoDB COMMENT='Bs'\n/*!50100 PARTITION BY HASH (`id`)\nPARTITIONS 2 */;\n\
                   CREATE TABLE `c` (\n  `id` int NOT NULL\n) ENGINE=InnoDB COMMENT='Cs'\n\
                   /*!50100 PARTITION BY LIST (`id`)\n(PARTITION p0 VALUES IN (1) COMMENT 'p') */;";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let comments: Vec<_> = s.tables.values().map(|t| t.comment.as_deref()).collect();
        assert_eq!(comments, [None, Some("Bs"), Some("Cs")]);
    }

    #[test]
    fn set_default_of_a_reference_is_no_default() {
        let sql = "CREATE TABLE public.a (b int DEFAULT 0 REFERENCES t (id) ON DELETE SET DEFAULT, \
                   c int DEFAULT 1 REFERENCES t (id) ON DELETE SET DEFAULT ON UPDATE CASCADE);";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        let a = table(&s, "public", "a");
        let defaults: Vec<_> = a.columns.iter().map(|c| c.default.as_deref()).collect();
        assert_eq!(defaults, [Some("0"), Some("1")]);
        assert_eq!(a.foreign_keys[1].on_delete, Some(ErAction::SetDefault));
        assert_eq!(a.foreign_keys[1].on_update, Some(ErAction::Cascade));
    }

    #[test]
    fn the_name_of_an_index_follows_index() {
        let sql = "CREATE TABLE t (a int, b int);\nCREATE INDEX ix USING BTREE ON t (a);\n\
                   CREATE INDEX IF NOT EXISTS iy ON t (b);";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        let names: Vec<_> = table(&s, "", "t").indexes.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["ix", "iy"]);
        let sql = "CREATE TABLE t (a int);\nCREATE INDEX CONCURRENTLY ix ON t (a);\n\
                   CREATE INDEX ON t (a);";
        let s = parse(sql.as_bytes(), Dialect::Postgres);
        let names: Vec<_> =
            table(&s, "public", "t").indexes.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["ix", ""]);
    }

    #[test]
    fn alter_table_modify_and_change_redefine_a_column() {
        // As phpMyAdmin exports a table: keys and counting by ALTER TABLE.
        let sql = "CREATE TABLE `t` (\n  `id` int(11) NOT NULL,\n  `name` varchar(20) DEFAULT \
                   NULL,\n  `x` int(11) NOT NULL\n);\nALTER TABLE `t`\n  ADD PRIMARY KEY (`id`),\n  \
                   ADD KEY `ix` (`name`);\nALTER TABLE `t`\n  MODIFY `id` int(11) NOT NULL \
                   AUTO_INCREMENT, AUTO_INCREMENT=5;\nALTER TABLE `t` CHANGE COLUMN `name` `title` \
                   varchar(40) NOT NULL COMMENT 'T' AFTER `x`, MODIFY `x` bigint FIRST;";
        let s = parse(sql.as_bytes(), Dialect::MySql);
        assert_eq!(s.problems, []);
        assert_eq!(s.skipped.get("ALTER TABLE"), None);
        let t = table(&s, "", "t");
        let cols: Vec<_> = t.columns.iter().map(|c| format!("{} {}", c.name, c.datatype)).collect();
        assert_eq!(cols, ["x bigint", "id int(11)", "title varchar(40)"]);
        assert!(t.columns[1].auto_increment && t.columns[1].not_null);
        assert!(t.columns[2].not_null && !t.columns[0].not_null);
        assert_eq!(t.columns[2].comment.as_deref(), Some("T"));
        assert_eq!(t.primary_key, ["id"]);
        assert_eq!(t.indexes[0].columns, ["title"]);
        let sql = "CREATE TABLE t (id int);\nALTER TABLE t MODIFY nope int;\n\
                   ALTER TABLE u MODIFY id int;";
        let kinds: Vec<_> = parse(sql.as_bytes(), Dialect::MySql)
            .problems
            .iter()
            .map(|p| (p.line, p.kind))
            .collect();
        assert_eq!(kinds, [(2, ProblemKind::Column), (3, ProblemKind::UnknownTable)]);
    }
}
