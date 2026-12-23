//! Cutting a dump into statements, as `mysqldump`, `mariadb-dump`, `pg_dump` and SQLite's
//! `.dump` write them.
//!
//! Works on bytes: data in `INSERT`s may be binary and need not be UTF-8, and lines may be
//! megabytes long. Comments are dropped, except MySQL's version comments `/*!40101 …*/` and
//! MariaDB's `/*M!100616 …*/`, whose content is code. Strings, quoted names, PostgreSQL's
//! `$tag$` bodies, SQLite's triggers, `DELIMITER` and the data after `COPY … FROM stdin;` are
//! kept whole.

use std::ops::Range;

use crate::dialect::Dialect;

/// One statement without its delimiter and comments, and the line it starts on (from 1).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Statement {
    pub line: usize,
    pub text: Vec<u8>,
}

/// The statements of `bytes` in order. A byte order mark is skipped.
pub fn split(bytes: &[u8], dialect: Dialect) -> Splitter<'_> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    Splitter { s: bytes, i: 0, line: 1, dialect, delimiter: b";".to_vec(), at_line_start: true }
}

pub struct Splitter<'a> {
    s: &'a [u8],
    i: usize,
    line: usize,
    dialect: Dialect,
    delimiter: Vec<u8>,
    at_line_start: bool,
}

impl Splitter<'_> {
    fn line_end(&self, from: usize) -> usize {
        self.s[from..].iter().position(|&b| b == b'\n').map_or(self.s.len(), |p| from + p)
    }

    /// Moves past the line that starts at `self.i` (and its line break).
    fn skip_line(&mut self) {
        let end = self.line_end(self.i);
        if end < self.s.len() {
            self.line += 1;
        }
        self.i = (end + 1).min(self.s.len());
    }

    /// Whole-line constructs where no statement is open: `DELIMITER` (MySQL), psql's
    /// meta-commands such as `\restrict` (PostgreSQL) and those of SQLite's shell such as
    /// `.mode`. True if the line was used up.
    fn line_command(&mut self) -> bool {
        let end = self.line_end(self.i);
        let line = self.s[self.i..end].trim_ascii();
        if self.dialect.is_mysql()
            && line.len() > 10
            && line[..10].eq_ignore_ascii_case(b"DELIMITER ")
        {
            let d = line[10..].trim_ascii();
            self.delimiter = if d.is_empty() { b";".to_vec() } else { d.to_vec() };
            self.skip_line();
            return true;
        }
        let command = match self.dialect {
            Dialect::MySql | Dialect::MariaDb => None,
            Dialect::Postgres => Some(&b'\\'),
            Dialect::Sqlite => Some(&b'.'),
        };
        if command.is_some() && line.first() == command {
            self.skip_line();
            return true;
        }
        false
    }

    /// After `COPY … FROM stdin;`: the data rows up to the line `\.`.
    fn skip_copy_data(&mut self) {
        // The rest of the COPY line.
        self.skip_line();
        while self.i < self.s.len() {
            let end = self.line_end(self.i);
            let row = &self.s[self.i..end];
            let done = row.strip_suffix(b"\r").unwrap_or(row) == b"\\.";
            self.skip_line();
            if done {
                break;
            }
        }
        self.at_line_start = true;
    }
}

/// Whether the string or quoted name at `i` of `s` escapes with backslashes: in MySQL every
/// string does, in PostgreSQL only an `E'…'` string, in SQLite none.
pub(crate) fn backslash_escapes(s: &[u8], i: usize, dialect: Dialect) -> bool {
    let q = s[i];
    q != b'`'
        && (dialect.is_mysql()
            || (dialect == Dialect::Postgres
                && q == b'\''
                && i > 0
                && s[i - 1].eq_ignore_ascii_case(&b'e')
                && (i < 2 || !is_ident(s[i - 2]))))
}

/// Whether `c` opens a string or a quoted name: SQLite reads `[name]` as well.
pub(crate) fn opens_quote(c: u8, dialect: Dialect) -> bool {
    matches!(c, b'\'' | b'"' | b'`') || c == b'[' && dialect == Dialect::Sqlite
}

/// The end (exclusive) of the string or quoted name that starts at `i` of `s`.
pub(crate) fn quoted_end(s: &[u8], i: usize, dialect: Dialect) -> usize {
    let q = s[i];
    if q == b'[' {
        // Nothing stands for a `]` inside.
        return s[i..].iter().position(|&b| b == b']').map_or(s.len(), |p| i + p + 1);
    }
    let escapes = backslash_escapes(s, i, dialect);
    let mut j = i + 1;
    while j < s.len() {
        if escapes && s[j] == b'\\' {
            j += 2;
            continue;
        }
        if s[j] == q {
            if s.get(j + 1) == Some(&q) {
                j += 2;
                continue;
            }
            return j + 1;
        }
        j += 1;
    }
    s.len()
}

/// The `$tag$ … $tag$` body that starts at `i` of `s` (PostgreSQL), if one starts there: the
/// body without its tags, and where the closing tag ends (exclusive).
pub(crate) fn dollar_quoted(s: &[u8], i: usize) -> Option<(Range<usize>, usize)> {
    if i > 0 && is_ident(s[i - 1]) {
        return None;
    }
    let mut j = i + 1;
    if j < s.len() && (s[j].is_ascii_alphabetic() || s[j] == b'_') {
        while j < s.len() && (s[j].is_ascii_alphanumeric() || s[j] == b'_') {
            j += 1;
        }
    }
    if s.get(j) != Some(&b'$') {
        return None;
    }
    let tag = &s[i..=j];
    let body = j + 1;
    Some(match find(&s[body..], tag) {
        Some(p) => (body..body + p, body + p + tag.len()),
        None => (body..s.len(), s.len()),
    })
}

impl Iterator for Splitter<'_> {
    type Item = Statement;

    fn next(&mut self) -> Option<Statement> {
        let mut buf: Vec<u8> = Vec::new();
        let mut start: Option<usize> = None;
        let n = self.s.len();
        let mysql = self.dialect.is_mysql();
        while self.i < n {
            if self.at_line_start {
                if start.is_none() && self.line_command() {
                    continue;
                }
                self.at_line_start = false;
            }
            let i = self.i;
            let c = self.s[i];
            if c == b'\n' {
                self.line += 1;
                self.at_line_start = true;
                if start.is_some() {
                    buf.push(c);
                }
                self.i += 1;
                continue;
            }
            let next = self.s.get(i + 1).copied();
            let dash_comment = c == b'-'
                && next == Some(b'-')
                && (!mysql || self.s.get(i + 2).is_none_or(|b| b.is_ascii_whitespace()));
            if dash_comment || (mysql && c == b'#') {
                self.i = self.line_end(i);
                continue;
            }
            if c == b'/' && next == Some(b'*') {
                let end = find(&self.s[i + 2..], b"*/").map_or(n, |p| i + 2 + p);
                let body = &self.s[i + 2..end];
                self.i = (end + 2).min(n);
                let first_line = self.line;
                self.line += count_lines(body);
                if mysql
                    && let Some(code) = versioned(body)
                    && !code.trim_ascii().starts_with(b"\\")
                    && !code.trim_ascii().is_empty()
                {
                    start.get_or_insert(first_line);
                    buf.push(b' ');
                    buf.extend_from_slice(code);
                    buf.push(b' ');
                }
                continue;
            }
            let quoted = match c {
                _ if opens_quote(c, self.dialect) => Some(quoted_end(self.s, i, self.dialect)),
                b'$' if self.dialect == Dialect::Postgres => {
                    dollar_quoted(self.s, i).map(|(_, end)| end)
                }
                _ => None,
            };
            if let Some(end) = quoted {
                start.get_or_insert(self.line);
                let part = &self.s[i..end];
                self.line += count_lines(part);
                buf.extend_from_slice(part);
                self.i = end;
                continue;
            }
            if self.s[i..].starts_with(&self.delimiter)
                && !(self.dialect == Dialect::Sqlite && in_trigger(&buf))
            {
                self.i += self.delimiter.len();
                let Some(line) = start else { continue };
                let text = buf.trim_ascii().to_vec();
                if self.dialect == Dialect::Postgres && is_copy_from_stdin(&text) {
                    self.skip_copy_data();
                }
                return Some(Statement { line, text });
            }
            if !c.is_ascii_whitespace() {
                start.get_or_insert(self.line);
            }
            if start.is_some() {
                buf.push(c);
            }
            self.i += 1;
        }
        start.map(|line| Statement { line, text: buf.trim_ascii().to_vec() })
    }
}

/// The code inside a version comment (`!40101 …`, `M!100616 …`), without the marker.
fn versioned(body: &[u8]) -> Option<&[u8]> {
    let rest = body.strip_prefix(b"!").or_else(|| body.strip_prefix(b"M!"))?;
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    Some(&rest[digits..])
}

fn is_copy_from_stdin(text: &[u8]) -> bool {
    let upper = text.to_ascii_uppercase();
    upper.starts_with(b"COPY") && upper.ends_with(b"FROM STDIN")
}

/// Whether `text`, up to a `;`, is a trigger of SQLite that goes on after it: only `; END;`
/// ends one (as `sqlite3_complete` reads it).
fn in_trigger(text: &[u8]) -> bool {
    let mut words = text
        .split(u8::is_ascii_whitespace)
        .filter(|w| !w.is_empty())
        .take(3)
        .map(<[u8]>::to_ascii_uppercase);
    if words.next().as_deref() != Some(b"CREATE") {
        return false;
    }
    let second = words.next();
    let second = match second.as_deref() {
        Some(b"TEMP" | b"TEMPORARY") => words.next(),
        _ => second,
    };
    if second.as_deref() != Some(b"TRIGGER") {
        return false;
    }
    let text = text.trim_ascii_end();
    let (body, end) = text.split_at(text.len().saturating_sub(3));
    !(end.eq_ignore_ascii_case(b"END") && body.trim_ascii_end().ends_with(b";"))
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}

fn count_lines(s: &[u8]) -> usize {
    s.iter().filter(|&&b| b == b'\n').count()
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    let mut from = 0;
    while let Some(p) = haystack[from..].iter().position(|&b| b == first) {
        let at = from + p;
        if haystack[at..].starts_with(needle) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(sql: &str, dialect: Dialect) -> Vec<(usize, String)> {
        split(sql.as_bytes(), dialect)
            .map(|s| (s.line, String::from_utf8(s.text).unwrap()))
            .collect()
    }

    fn only(sql: &str, dialect: Dialect) -> Vec<String> {
        texts(sql, dialect).into_iter().map(|(_, t)| t).collect()
    }

    #[test]
    fn semicolons_in_strings_and_names_do_not_end_a_statement() {
        let sql = "INSERT INTO t VALUES ('a;b', 'O\\'Brien;');\nSELECT `x;y` FROM t;";
        assert_eq!(
            only(sql, Dialect::MySql),
            ["INSERT INTO t VALUES ('a;b', 'O\\'Brien;')", "SELECT `x;y` FROM t"]
        );
        let pg = "INSERT INTO t VALUES ('O''Brien; x', E'it\\'s;');\nSELECT \"a;\" FROM t;";
        assert_eq!(
            only(pg, Dialect::Postgres),
            ["INSERT INTO t VALUES ('O''Brien; x', E'it\\'s;')", "SELECT \"a;\" FROM t"]
        );
    }

    #[test]
    fn comments_go_and_version_comments_stay() {
        let sql = "-- head\n/*!40101 SET NAMES utf8mb4 */;\n# hash\n/* plain; */ SELECT 1;\n\
                   /*M!999999\\- enable the sandbox mode */\nSELECT 2;";
        assert_eq!(
            texts(sql, Dialect::MariaDb),
            [(2, "SET NAMES utf8mb4".to_owned()), (4, "SELECT 1".into()), (6, "SELECT 2".into())]
        );
        // MySQL needs a space after `--`; PostgreSQL does not.
        assert_eq!(only("SELECT 1--1;", Dialect::MySql), ["SELECT 1--1"]);
        assert_eq!(only("SELECT 1--1;\nSELECT 2;", Dialect::Postgres), ["SELECT 1\nSELECT 2"]);
    }

    #[test]
    fn delimiter_changes_what_ends_a_statement() {
        let sql = "DELIMITER ;;\n/*!50003 CREATE*/ /*!50003 TRIGGER t BEFORE INSERT ON a FOR EACH \
                   ROW BEGIN\n  -- note; here\n  SET NEW.x = 1;\nEND */;;\nDELIMITER ;\nSELECT 1;";
        let got = only(sql, Dialect::MySql);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].contains("SET NEW.x = 1;") && got[0].ends_with("END"), "{}", got[0]);
        assert_eq!(got[1], "SELECT 1");
    }

    #[test]
    fn dollar_bodies_copy_data_and_meta_commands() {
        let sql = "\\restrict KEY\nCREATE FUNCTION f() RETURNS int AS $body$ SELECT 1; -- x\n\
                   $body$;\nCOPY public.t (a, b) FROM stdin;\n1\t'x;y\n2\t\\N\n\\.\n\
                   SELECT $$a;b$$, $1;\n\\unrestrict KEY\n";
        let got = texts(sql, Dialect::Postgres);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got[0].1.ends_with("$body$ SELECT 1; -- x\n$body$"));
        assert_eq!(got[1], (4, "COPY public.t (a, b) FROM stdin".to_owned()));
        assert_eq!(got[2], (8, "SELECT $$a;b$$, $1".to_owned()));
    }

    #[test]
    fn binary_data_crlf_and_bom() {
        let mut sql = b"\xef\xbb\xbfCREATE TABLE a (id int);\r\nINSERT INTO a VALUES (_binary '\x00\xff\\'\xc0');\r\n"
            .to_vec();
        sql.extend_from_slice(b"SELECT 1");
        let got: Vec<_> = split(&sql, Dialect::MySql).collect();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].text, b"CREATE TABLE a (id int)");
        assert_eq!(got[1].line, 2);
        assert_eq!(got[2], Statement { line: 3, text: b"SELECT 1".to_vec() });
    }

    #[test]
    fn sqlite_names_triggers_and_shell_commands() {
        let sql = ".mode list\nCREATE TABLE [a;b] (\"x;y\" text DEFAULT 'C:\\');\n\
                   CREATE TEMP TRIGGER t AFTER INSERT ON a BEGIN\n  UPDATE a SET x = CASE WHEN 1 \
                   THEN 2 END;\n  SELECT 'END;';\nEND;\nSELECT 1--1;\n;";
        let got = texts(sql, Dialect::Sqlite);
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[0], (2, "CREATE TABLE [a;b] (\"x;y\" text DEFAULT 'C:\\')".to_owned()));
        assert!(got[1].1.starts_with("CREATE TEMP TRIGGER") && got[1].1.ends_with("END;';\nEND"));
        assert_eq!(got[2], (7, "SELECT 1".to_owned()));
    }

    #[test]
    fn empty_statements_are_dropped() {
        assert_eq!(only(";;\n ; SELECT 1;;", Dialect::MySql), ["SELECT 1"]);
    }
}
