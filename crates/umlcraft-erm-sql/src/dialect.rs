//! Which database wrote a dump, and the name of the database if the dump says it.

use std::fmt;

use crate::split::find;

/// The SQL dialect of a dump. MySQL and MariaDB read the same; they are kept apart for the
/// report.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Dialect {
    MySql,
    MariaDb,
    Postgres,
    Sqlite,
}

impl Dialect {
    pub const ALL: [Self; 4] = [Self::MySql, Self::MariaDb, Self::Postgres, Self::Sqlite];

    /// MySQL syntax: backticks, `#` comments, backslash escapes, `/*!…*/`, `DELIMITER`.
    pub const fn is_mysql(self) -> bool {
        matches!(self, Self::MySql | Self::MariaDb)
    }

    /// Whether what is written for `other` reads the same here: the types, conditions and
    /// defaults of MySQL and MariaDB do.
    pub fn same_family(self, other: Self) -> bool {
        self == other || self.is_mysql() && other.is_mysql()
    }

    /// Whether unquoted names keep the case they are written with, and columns are found
    /// without regard to it (MySQL, SQLite). PostgreSQL folds unquoted names to lower case
    /// and tells `"Id"` from `id`.
    pub const fn ignores_case(self) -> bool {
        !matches!(self, Self::Postgres)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Postgres => "PostgreSQL",
            Self::Sqlite => "SQLite",
        }
    }
}

impl fmt::Display for Dialect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How far into the file the dump tools' header comments are looked for. MariaDB writes a
/// sandbox comment before its header, so it is not always the first line.
const HEADER: usize = 2048;
/// How far the guess looks when there is no header (scripts written by hand).
const GUESS: usize = 20_000;

/// The dialect after the header of `mysqldump`, `mariadb-dump` or `pg_dump`; without one a
/// guess from the code (not the comments): `ENGINE=` or `AUTO_INCREMENT` mean MySQL, what
/// only SQLite writes ([`sqlite_line`]) SQLite, other backticks MySQL, else PostgreSQL.
pub fn detect(bytes: &[u8]) -> Dialect {
    let head = &bytes[..bytes.len().min(HEADER)];
    let contains = |haystack: &[u8], needle: &[u8]| find(haystack, needle).is_some();
    if contains(head, b"-- MariaDB dump") {
        return Dialect::MariaDb;
    }
    if contains(head, b"-- MySQL dump") {
        return Dialect::MySql;
    }
    if contains(head, b"PostgreSQL database dump") {
        return Dialect::Postgres;
    }
    let code = &bytes[..bytes.len().min(GUESS)];
    let (mut mysql, mut sqlite, mut backtick) = (false, false, false);
    for line in code.split(|&b| b == b'\n').map(<[u8]>::trim_ascii) {
        if line.starts_with(b"--") || line.starts_with(b"#") {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        mysql |= contains(&upper, b"ENGINE=") || contains(&upper, b"AUTO_INCREMENT");
        sqlite |= sqlite_line(&upper);
        backtick |= line.contains(&b'`');
    }
    if mysql || backtick && !sqlite {
        Dialect::MySql
    } else if sqlite {
        Dialect::Sqlite
    } else {
        Dialect::Postgres
    }
}

/// Whether a line (in upper case) is one only SQLite reads: a `PRAGMA` (its `.dump` starts
/// with one), `AUTOINCREMENT`, one of its own tables (`sqlite_sequence`), the table options
/// `WITHOUT ROWID` and `STRICT`, or a table named in brackets.
fn sqlite_line(upper: &[u8]) -> bool {
    let contains = |needle: &[u8]| find(upper, needle).is_some();
    let strict = upper.strip_prefix(b")").is_some_and(|rest| {
        rest.trim_ascii().strip_suffix(b";").unwrap_or(rest).trim_ascii() == b"STRICT"
    });
    upper.starts_with(b"PRAGMA ")
        || contains(b"AUTOINCREMENT")
        || contains(b"SQLITE_")
        || contains(b"WITHOUT ROWID")
        || contains(b"CREATE TABLE [")
        || strict
}

/// The name of the database from the header line `-- Host: … Database: flug` of
/// `mysqldump`/`mariadb-dump`. `USE` and `CREATE DATABASE` are read with the statements.
pub fn header_database(bytes: &[u8]) -> Option<String> {
    let head = &bytes[..bytes.len().min(HEADER)];
    head.split(|&b| b == b'\n').find_map(|line| {
        let line = std::str::from_utf8(line).ok()?;
        let rest = line.strip_prefix("-- Host:")?;
        let name = rest.split("Database:").nth(1)?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_name_the_dialect() {
        assert_eq!(detect(b"-- MySQL dump 10.13  Distrib 9.7.4\n"), Dialect::MySql);
        let maria = b"/*M!999999\\- enable the sandbox mode */ \n-- MariaDB dump 10.20\n";
        assert_eq!(detect(maria), Dialect::MariaDb);
        assert_eq!(detect(b"--\n-- PostgreSQL database dump\n--\n"), Dialect::Postgres);
    }

    #[test]
    fn without_header_the_code_decides() {
        assert_eq!(detect(b"CREATE TABLE `a` (id int);"), Dialect::MySql);
        assert_eq!(detect(b"CREATE TABLE a (id int) engine=InnoDB;"), Dialect::MySql);
        // A backtick in a comment does not make it MySQL.
        assert_eq!(detect(b"-- the schema `fracht`\nCREATE TABLE a (id int);"), Dialect::Postgres);
    }

    #[test]
    fn sqlite_is_known_by_what_only_it_writes() {
        for sql in [
            "PRAGMA foreign_keys=OFF;\nBEGIN TRANSACTION;\nCREATE TABLE a (id int);",
            "CREATE TABLE `a` (`id` INTEGER PRIMARY KEY AUTOINCREMENT);",
            "CREATE TABLE a (id int);\nCREATE TABLE sqlite_sequence(name,seq);",
            "CREATE TABLE a (\n  id text PRIMARY KEY\n) WITHOUT ROWID;",
            "CREATE TABLE a (\n  id text PRIMARY KEY\n) strict;",
            "create table [a] ([id] integer);",
        ] {
            assert_eq!(detect(sql.as_bytes()), Dialect::Sqlite, "{sql}");
        }
        let mysql = b"CREATE TABLE a (id int AUTO_INCREMENT PRIMARY KEY);";
        assert_eq!(detect(mysql), Dialect::MySql);
        let comment = b"-- not for sqlite_sequence\nCREATE TABLE a (id integer PRIMARY KEY);";
        assert_eq!(detect(comment), Dialect::Postgres);
    }

    #[test]
    fn the_header_names_the_database() {
        let dump = b"-- MySQL dump 10.13\n--\n-- Host: 127.0.0.1    Database: flug\n";
        assert_eq!(header_database(dump).as_deref(), Some("flug"));
        assert_eq!(header_database(b"-- Host: localhost    Database: \n"), None);
    }
}
