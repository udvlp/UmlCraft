//! Types and conditions from one dialect in the other, for [`crate::ddl`]: what a PostgreSQL
//! dump writes as `character varying(50)` or `timestamp without time zone` is `varchar(50)`
//! and `datetime` in MySQL, MySQL's `int unsigned` and `longtext` are `bigint` and `text` in
//! PostgreSQL. A type the other dialect knows by the same name stays as it is.
//!
//! Without a source dialect (a diagram drawn by hand) only names the target does not know
//! are translated; `timestamp` and `real`, which both know but mean something else by, stay.

use std::fmt;

use crate::dialect::Dialect;

/// A type as written, in three parts: `int(10) unsigned` is `int`, `10` and `unsigned`,
/// `numeric(8,2)[]` is `numeric`, `8,2` and `[]`; a type without parentheses is its base
/// alone (`text[]`, `int unsigned`). It writes itself back as SQL does.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct TypeParts {
    /// The name before the parentheses.
    pub base: String,
    /// What the parentheses hold, trimmed.
    pub args: Option<String>,
    /// What follows them: `unsigned`, `without time zone`, an array's `[]`.
    pub suffix: String,
}

impl TypeParts {
    pub fn parse(datatype: &str) -> Self {
        let t = datatype.trim();
        let Some(open) = t.find('(') else {
            return Self { base: t.to_owned(), ..Self::default() };
        };
        let close =
            matching(t, open).or_else(|| t.rfind(')').filter(|&c| c > open)).unwrap_or(t.len());
        Self {
            base: t[..open].trim().to_owned(),
            args: Some(t[open + 1..close].trim().to_owned()),
            suffix: t.get(close + 1..).unwrap_or_default().trim().to_owned(),
        }
    }

    /// A type as the model keeps it, without its length (`int unsigned`, `numeric[]`), and
    /// the length (`10`, `8,2`).
    pub fn of_attribute(datatype: &str, length: &str) -> Self {
        let (datatype, length) = (datatype.trim(), length.trim());
        let lower = datatype.to_ascii_lowercase();
        let at =
            [" unsigned", " signed", " zerofill", " without time zone", " with time zone", "["]
                .into_iter()
                .filter_map(|s| lower.find(s))
                .min()
                .unwrap_or(datatype.len());
        Self {
            base: datatype[..at].trim_end().to_owned(),
            args: Some(length.to_owned()),
            suffix: datatype[at..].trim().to_owned(),
        }
    }

    /// The lower-case base with single spaces: `varchar(20)` → `varchar`,
    /// `timestamp(3) without time zone` → `timestamp`, `int unsigned` → `int unsigned`.
    pub fn name(&self) -> String {
        self.base.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
    }

    /// The type without its parentheses: `int unsigned`, `numeric[]`.
    pub fn words(&self) -> String {
        Self { args: None, ..self.clone() }.to_string()
    }

    /// The arguments if they are a length or a precision and scale (`50`, `8,2`), without
    /// white space.
    pub fn length(&self) -> Option<String> {
        let args: String = self.args.as_deref()?.chars().filter(|c| !c.is_whitespace()).collect();
        let number = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        let parts: Vec<&str> = args.split(',').collect();
        (parts.len() <= 2 && parts.iter().all(|p| number(p))).then_some(args)
    }
}

impl fmt::Display for TypeParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base)?;
        if let Some(args) = &self.args {
            write!(f, "({args})")?;
        }
        match self.suffix.as_str() {
            "" => Ok(()),
            s if s.starts_with('[') => f.write_str(s),
            s => write!(f, " {s}"),
        }
    }
}

/// `datatype` (with its length, as [`crate::ddl`] writes it) for `to`, coming from `from`.
pub fn datatype(datatype: &str, from: Option<Dialect>, to: Dialect) -> String {
    let t = datatype.trim();
    if from.is_some_and(|f| f.is_mysql() == to.is_mysql()) {
        return t.to_owned();
    }
    let known = from.is_some();
    let parts = TypeParts::parse(t);
    let words: Vec<String> =
        parts.words().split_whitespace().map(str::to_ascii_lowercase).collect();
    let args = parts.args;
    let arg = |base: &str| match &args {
        Some(a) => format!("{base}({a})"),
        None => base.to_owned(),
    };
    let has = |w: &str| words.iter().any(|x| x == w);
    let base: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !matches!(*w, "unsigned" | "signed" | "zerofill"))
        .collect();
    let base = base.join(" ");
    // Drawn by hand: a name both dialects know stays.
    const BOTH: [&str; 16] = [
        "int",
        "integer",
        "smallint",
        "bigint",
        "decimal",
        "numeric",
        "real",
        "float",
        "char",
        "varchar",
        "text",
        "boolean",
        "date",
        "time",
        "timestamp",
        "json",
    ];
    if !known && !has("unsigned") && BOTH.contains(&base.as_str()) {
        return t.to_owned();
    }
    if to.is_mysql() {
        if base.ends_with("[]") {
            return "json".to_owned();
        }
        let out = match base.as_str() {
            "character varying" | "varchar" if args.is_none() => "varchar(255)".to_owned(),
            "character varying" => arg("varchar"),
            "character" | "bpchar" => arg("char"),
            "timestamp without time zone" => arg("datetime"),
            "timestamp" if known => arg("datetime"),
            "timestamp with time zone" | "timestamptz" => arg("timestamp"),
            "time without time zone" | "time with time zone" | "timetz" => arg("time"),
            "integer" | "int4" => "int".to_owned(),
            "int8" | "bigserial" | "serial8" => "bigint".to_owned(),
            "int2" | "smallserial" | "serial2" => "smallint".to_owned(),
            "serial" | "serial4" => "int".to_owned(),
            "double precision" | "float8" => "double".to_owned(),
            "float4" => "float".to_owned(),
            "real" if known => "float".to_owned(),
            "bool" => "boolean".to_owned(),
            "bytea" => "longblob".to_owned(),
            "money" => "decimal(19,2)".to_owned(),
            "uuid" => "char(36)".to_owned(),
            "jsonb" => "json".to_owned(),
            "inet" | "cidr" => "varchar(45)".to_owned(),
            "macaddr" | "macaddr8" => "varchar(23)".to_owned(),
            "interval" => "varchar(64)".to_owned(),
            "xml" | "citext" | "name" | "tsvector" => "text".to_owned(),
            // MySQL reads a bare `decimal` as `decimal(10,0)`, which rounds 12.50 to 13: an
            // unconstrained `numeric` gets MySQL's widest instead.
            "numeric" if args.is_none() => "decimal(65,30)".to_owned(),
            "numeric" => arg("decimal"),
            _ => t.to_owned(),
        };
        return out;
    }
    let unsigned = has("unsigned");
    let out = match base.as_str() {
        "tinyint" if args.as_deref() == Some("1") => "boolean",
        "tinyint" => "smallint",
        "smallint" if unsigned => "integer",
        "smallint" => "smallint",
        "mediumint" => "integer",
        "int" | "integer" if unsigned => "bigint",
        "int" | "integer" => "integer",
        "bigint" if unsigned => "numeric(20)",
        "bigint" => "bigint",
        "datetime" => return arg("timestamp"),
        "year" => "smallint",
        "double" => "double precision",
        "real" if known => "double precision",
        "float" if known => "real",
        "decimal" | "dec" | "fixed" | "numeric" => return arg("numeric"),
        "tinytext" | "mediumtext" | "longtext" => "text",
        "tinyblob" | "blob" | "mediumblob" | "longblob" | "binary" | "varbinary" => "bytea",
        "set" => "text",
        _ if unsigned => return arg(&base),
        _ => return t.to_owned(),
    };
    out.to_owned()
}

/// The values of MySQL's `enum('a','b')`, if `datatype` is one.
pub fn enum_values(datatype: &str) -> Option<Vec<String>> {
    let t = datatype.trim();
    let lower = t.to_ascii_lowercase();
    if !lower.starts_with("enum") {
        return None;
    }
    let open = t.find('(')?;
    // Typed text: `enum)x(` has its parentheses the wrong way round.
    let close = t.rfind(')').filter(|&c| c > open)?;
    let mut values = Vec::new();
    let inner: Vec<char> = t[open + 1..close].chars().collect();
    let mut k = 0;
    while k < inner.len() {
        if inner[k] != '\'' {
            k += 1;
            continue;
        }
        let mut v = String::new();
        k += 1;
        while k < inner.len() {
            match inner[k] {
                '\'' if inner.get(k + 1) == Some(&'\'') => {
                    v.push('\'');
                    k += 2;
                }
                '\'' => break,
                '\\' if k + 1 < inner.len() => {
                    v.push(inner[k + 1]);
                    k += 2;
                }
                c => {
                    v.push(c);
                    k += 1;
                }
            }
        }
        values.push(v);
        k += 1;
    }
    Some(values)
}

/// A default that is a keyword or an expression, of `from` (`None`: drawn) for `to`; `None`
/// if `to` has nothing like it. `datatype` is the column's type in `to`: MySQL wants the
/// current time with the column's fractional seconds. A literal in parentheses comes out as
/// it is (`(_utf8mb4'x')` → `'x'` for PostgreSQL).
pub fn default_expression(
    expr: &str,
    from: Option<Dialect>,
    to: Dialect,
    datatype: &str,
) -> Option<String> {
    let mut e = expr.trim().to_owned();
    if !to.is_mysql() {
        e = condition(&e, from, to)?;
    }
    while e.starts_with('(') && matching(&e, 0) == Some(e.len() - 1) {
        e = e[1..e.len() - 1].trim().to_owned();
    }
    let lower: String = e.to_ascii_lowercase().split_whitespace().collect();
    let (call, args) = match lower.split_once('(') {
        Some((call, rest)) => (call, rest.strip_suffix(')')),
        None => (lower.as_str(), None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let quoted = e.starts_with('\'') && e.ends_with('\'') && e.len() >= 2;
    let number = e.parse::<f64>().is_ok() && e.bytes().any(|b| b.is_ascii_digit());
    if quoted && !e[1..e.len() - 1].contains('\'') || number && !e.contains("::") {
        return Some(e);
    }
    let now = matches!(call, "current_timestamp" | "now" | "localtimestamp" | "localtime");
    let out = match (call, args) {
        ("null" | "true" | "false", None) => e.to_ascii_uppercase(),
        _ if now && args.is_none_or(|a| a.is_empty() || digits(a)) => {
            // MySQL wants the column's precision, PostgreSQL takes the default's.
            let precision = if to.is_mysql() {
                TypeParts::parse(datatype).args.filter(|l| digits(l) && l != "0")
            } else {
                args.filter(|a| digits(a)).map(str::to_owned)
            };
            match precision {
                Some(p) => format!("CURRENT_TIMESTAMP({p})"),
                None => "CURRENT_TIMESTAMP".to_owned(),
            }
        }
        ("current_date" | "curdate", None | Some("")) => "CURRENT_DATE".to_owned(),
        ("current_time" | "curtime", None | Some("")) => "CURRENT_TIME".to_owned(),
        ("uuid" | "gen_random_uuid" | "uuid_generate_v4", Some("")) => {
            if to.is_mysql() { "uuid()" } else { "gen_random_uuid()" }.to_owned()
        }
        // Drawn: the expression is the user's.
        _ if from.is_none() => expr.trim().to_owned(),
        _ => return None,
    };
    Some(out)
}

/// A condition (`CHECK`) of `from` (`None`: drawn) for `to`, or `None` if it holds what `to`
/// cannot read. A backslash in a string is a character in PostgreSQL and starts an escape in
/// MySQL, so strings that come from the other dialect are written anew.
pub fn condition(text: &str, from: Option<Dialect>, to: Dialect) -> Option<String> {
    let from_postgres = from.is_some_and(|f| !f.is_mysql());
    let from_mysql = from.is_some_and(Dialect::is_mysql);
    if to.is_mysql() {
        let s = outside_strings(&any_array(text), |s| {
            let s = without_casts(s);
            let s = s.replace("!~~*", "NOT LIKE").replace("~~*", "LIKE");
            s.replace("!~~", "NOT LIKE").replace("~~", "LIKE")
        });
        if foreign_to_mysql(&s) {
            return None;
        }
        Some(if from_postgres { backslashes_doubled(&s) } else { s })
    } else {
        // MySQL quotes names with backticks and marks strings with their character set.
        let mut s = String::new();
        let mut chars = text.chars().peekable();
        let mut in_string = false;
        while let Some(c) = chars.next() {
            match c {
                // MySQL's escapes, read as MySQL reads them.
                '\\' if in_string && from_mysql => match chars.next() {
                    Some('\'') => s.push_str("''"),
                    Some('n') => s.push('\n'),
                    Some('r') => s.push('\r'),
                    Some('t') => s.push('\t'),
                    Some('b') => s.push('\u{8}'),
                    Some('Z') => s.push('\u{1a}'),
                    // Kept for `LIKE`, whose escape character is the backslash in both.
                    Some(e @ ('%' | '_')) => {
                        s.push('\\');
                        s.push(e);
                    }
                    Some(e) => s.push(e),
                    None => {}
                },
                '\'' => {
                    in_string = !in_string;
                    s.push(c);
                }
                '`' if !in_string => {
                    let name: String = chars.by_ref().take_while(|&c| c != '`').collect();
                    let plain = name
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit());
                    if plain {
                        s.push_str(&name);
                    } else {
                        s.push_str(&format!("\"{}\"", name.replace('"', "\"\"")));
                    }
                }
                '_' if !in_string && !s.ends_with(|p: char| p.is_alphanumeric() || p == '_') => {
                    // `_utf8mb4'x'`: the introducer goes, the string stays.
                    let word: String =
                        chars.clone().take_while(|c| c.is_ascii_alphanumeric()).collect();
                    if !word.is_empty() && chars.clone().nth(word.len()) == Some('\'') {
                        for _ in 0..word.len() {
                            chars.next();
                        }
                    } else {
                        s.push(c);
                    }
                }
                _ => s.push(c),
            }
        }
        Some(s)
    }
}

/// `text` with each backslash inside its strings doubled, as MySQL writes one.
fn backslashes_doubled(text: &str) -> String {
    segments(text)
        .map(|(string, part)| if string { part.replace('\\', r"\\") } else { part.to_owned() })
        .collect()
}

/// The parts of `text` outside and inside its strings in order, each with whether it is a
/// string: `x = 'it''s'` is `x = ` and `'it''s'`. A string has its quotes; one without an end
/// runs to the end of `text`.
pub(crate) fn segments(text: &str) -> impl Iterator<Item = (bool, &str)> {
    let b = text.as_bytes();
    let quote = move |from: usize| b[from..].iter().position(|&c| c == b'\'').map(|p| from + p);
    let mut i = 0;
    std::iter::from_fn(move || {
        let start = i;
        if start >= b.len() {
            return None;
        }
        if b[start] != b'\'' {
            i = quote(start).unwrap_or(b.len());
            return Some((false, &text[start..i]));
        }
        i = start + 1;
        while let Some(q) = quote(i) {
            i = q + 1;
            if b.get(i) != Some(&b'\'') {
                return Some((true, &text[start..i]));
            }
            i += 1;
        }
        i = b.len();
        Some((true, &text[start..i]))
    })
}

/// `text` with `f` applied to each part outside its strings (`'…'`, quotes doubled inside).
fn outside_strings(text: &str, f: impl Fn(&str) -> String) -> String {
    segments(text).map(|(string, part)| if string { part.to_owned() } else { f(part) }).collect()
}

/// Whether a condition holds what MySQL cannot read, outside its strings: a cast (`::`), an
/// array, a regular expression (`~`), a `$$` string or an `E'…'` string.
fn foreign_to_mysql(text: &str) -> bool {
    let mut before = "";
    for (string, part) in segments(text) {
        if string {
            let mut chars = before.chars().rev();
            let e_string = matches!(chars.next(), Some('E' | 'e'))
                && !chars.next().is_some_and(|p| p.is_alphanumeric() || p == '_');
            if e_string {
                return true;
            }
            before = "";
        } else if ["::", "ARRAY[", "~", "$$"].iter().any(|f| part.contains(f)) {
            return true;
        } else {
            before = part;
        }
    }
    false
}

/// `x = ANY ((ARRAY['a'::text, 'b'::text])::text[])` → `x IN ('a'::text, 'b'::text)`.
fn any_array(text: &str) -> String {
    let mut s = text.to_owned();
    while let Some(at) = s.find("= ANY (") {
        let open = at + "= ANY ".len();
        let Some(close) = matching(&s, open) else { break };
        let inside = &s[open..=close];
        let Some(a) = inside.find("ARRAY[") else { break };
        // The array's own end, not the one of a cast to `text[]` after it.
        let Some(b) = inside[a..].find(']').map(|b| a + b) else { break };
        let items = inside[a + "ARRAY[".len()..b].to_owned();
        s = format!("{}IN ({items}){}", &s[..at], &s[close + 1..]);
    }
    s
}

/// The `)` that closes the `(` at byte `open`, outside strings.
pub(crate) fn matching(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = 0;
    for (string, part) in segments(s) {
        let from = at;
        at += part.len();
        if string || at <= open {
            continue;
        }
        for (k, c) in part.char_indices().map(|(k, c)| (from + k, c)).filter(|&(k, _)| k >= open) {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Without PostgreSQL's casts: `(klasse)::text` → `(klasse)`, `'a'::character varying` → `'a'`.
fn without_casts(text: &str) -> String {
    const MORE: [&str; 6] = ["varying", "precision", "without", "with", "time", "zone"];
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("::") {
        out.push_str(&rest[..at]);
        rest = &rest[at + 2..];
        loop {
            let word = rest
                .find(|c: char| {
                    !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '"' | '[' | ']'))
                })
                .unwrap_or(rest.len());
            rest = &rest[word..];
            let trimmed = rest.trim_start();
            match MORE.iter().find(|m| trimmed.starts_with(*m)) {
                Some(_) if word > 0 => rest = trimmed,
                _ => break,
            }
        }
        // `(…)` of a type such as `character varying(5)`.
        if rest.starts_with('(')
            && let Some(close) = matching(rest, 0)
            && rest[1..close].chars().all(|c| c.is_ascii_digit() || c == ',' || c == ' ')
        {
            rest = &rest[close + 1..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PG: Option<Dialect> = Some(Dialect::Postgres);
    const MY: Option<Dialect> = Some(Dialect::MySql);

    #[test]
    fn postgresql_types_in_mysql() {
        let t = |d: &str| datatype(d, PG, Dialect::MySql);
        assert_eq!(t("character varying(120)"), "varchar(120)");
        assert_eq!(t("character(3)"), "char(3)");
        assert_eq!(t("timestamp without time zone"), "datetime");
        assert_eq!(t("timestamp(3) without time zone"), "datetime(3)");
        assert_eq!(t("timestamp"), "datetime");
        assert_eq!(t("integer"), "int");
        assert_eq!(t("numeric(8,2)"), "decimal(8,2)");
        assert_eq!(t("bytea"), "longblob");
        assert_eq!(t("text[]"), "json");
        assert_eq!(t("text"), "text");
        assert_eq!(t("smallint"), "smallint");
        // Unknown in the source: the name the target does not know alone.
        assert_eq!(datatype("timestamp", None, Dialect::MySql), "timestamp");
        assert_eq!(datatype("character varying(5)", None, Dialect::MySql), "varchar(5)");
        // Same family: as it is.
        assert_eq!(datatype("int(10) unsigned", MY, Dialect::MariaDb), "int(10) unsigned");
    }

    #[test]
    fn mysql_types_in_postgresql() {
        let t = |d: &str| datatype(d, MY, Dialect::Postgres);
        assert_eq!(t("int(10) unsigned"), "bigint");
        assert_eq!(t("int"), "integer");
        assert_eq!(t("tinyint(1)"), "boolean");
        assert_eq!(t("tinyint unsigned"), "smallint");
        assert_eq!(t("datetime(6)"), "timestamp(6)");
        assert_eq!(t("decimal(8,2) unsigned"), "numeric(8,2)");
        assert_eq!(t("longtext"), "text");
        assert_eq!(t("varbinary(64)"), "bytea");
        assert_eq!(t("varchar(40)"), "varchar(40)");
        assert_eq!(t("double"), "double precision");
    }

    #[test]
    fn types_come_apart_and_together_again() {
        let p = TypeParts::parse("timestamp( 3 ) without time zone[]");
        assert_eq!((p.base.as_str(), p.args.as_deref()), ("timestamp", Some("3")));
        assert_eq!(p.words(), "timestamp without time zone[]");
        assert_eq!(p.to_string(), "timestamp(3) without time zone[]");
        assert_eq!(TypeParts::parse("numeric(8, 2)").length().as_deref(), Some("8,2"));
        assert_eq!(TypeParts::parse("enum('a)','b')").args.as_deref(), Some("'a)','b'"));
        assert_eq!(TypeParts::parse("decimal(1,2,3)").length(), None);
        assert_eq!(TypeParts::parse("Character  Varying(5)").name(), "character varying");
        let joined = |t: &str, l: &str| TypeParts::of_attribute(t, l).to_string();
        assert_eq!(joined("numeric[]", "8,2"), "numeric(8,2)[]");
        assert_eq!(joined("int unsigned zerofill", "10"), "int(10) unsigned zerofill");
    }

    #[test]
    fn segments_keep_strings_whole() {
        let parts: Vec<_> = segments("a = 'it''s' OR b <> '' OR c = 'open").collect();
        assert_eq!(
            parts,
            [
                (false, "a = "),
                (true, "'it''s'"),
                (false, " OR b <> "),
                (true, "''"),
                (false, " OR c = "),
                (true, "'open")
            ]
        );
        assert_eq!(matching("f(')', (x))", 1), Some(10));
        assert_eq!(matching("f(x", 1), None);
    }

    #[test]
    fn enum_values_are_read() {
        assert_eq!(enum_values("enum('a','b''c')").unwrap(), ["a", "b'c"]);
        assert_eq!(enum_values("ENUM('x')").unwrap(), ["x"]);
        assert_eq!(enum_values("varchar(5)"), None);
    }

    #[test]
    fn conditions_move_between_the_dialects() {
        let my = |c: &str| condition(c, Some(Dialect::Postgres), Dialect::MySql);
        assert_eq!(my("sitze > 0").as_deref(), Some("sitze > 0"));
        assert_eq!(my("(VALUE)::text ~~ '%@%'::text").as_deref(), Some("(VALUE) LIKE '%@%'"));
        let any = "(klasse)::text = ANY ((ARRAY['economy'::character varying, \
                   'first'::character varying])::text[])";
        assert_eq!(my(any).as_deref(), Some("(klasse) IN ('economy', 'first')"));
        assert_eq!(my("x ~ '^a'"), None);
        assert_eq!(my("x = E'a\\'b'"), None);
        // Only outside strings: `'MALE'` ends with `E'`, and strings may hold `~` and `::`.
        let gender = "(gender)::text = ANY ((ARRAY['MALE'::character varying, \
                      'FEMALE'::character varying])::text[])";
        assert_eq!(my(gender).as_deref(), Some("(gender) IN ('MALE', 'FEMALE')"));
        assert_eq!(my("(m)::text <> 'a::b~c'::text").as_deref(), Some("(m) <> 'a::b~c'"));
        assert_eq!(my("x ~~ 'it''s ~~'").as_deref(), Some("x LIKE 'it''s ~~'"));
        let pg = |c: &str| condition(c, Some(Dialect::MySql), Dialect::Postgres);
        assert_eq!(pg("`a` > `b`").as_deref(), Some("a > b"));
        assert_eq!(pg("`Preis` >= 0").as_deref(), Some("\"Preis\" >= 0"));
        assert_eq!(pg("`k` in (_utf8mb4'x',_utf8mb4'y')").as_deref(), Some("k in ('x','y')"));
        assert_eq!(pg("v_x = 1").as_deref(), Some("v_x = 1"));
        // Backslashes: an escape in MySQL, a character in PostgreSQL.
        assert_eq!(pg(r"`p` <> _utf8mb4'\\'").as_deref(), Some(r"p <> '\'"));
        assert_eq!(pg(r"p <> 'it\'s'").as_deref(), Some("p <> 'it''s'"));
        assert_eq!(pg(r"p like '%\\_%'").as_deref(), Some(r"p like '%\_%'"));
        assert_eq!(my(r"path <> 'C:\'").as_deref(), Some(r"path <> 'C:\\'"));
        // Drawn: written for the target already.
        assert_eq!(condition(r"p <> 'C:\'", None, Dialect::MySql).as_deref(), Some(r"p <> 'C:\'"));
        // A backslash is a character in PostgreSQL, also at the end of a string.
        let drawn = |c: &str| condition(c, None, Dialect::Postgres);
        assert_eq!(drawn(r"p <> 'C:\'").as_deref(), Some(r"p <> 'C:\'"));
        assert_eq!(drawn(r"p <> 'C:\' AND q <> 'x'").as_deref(), Some(r"p <> 'C:\' AND q <> 'x'"));
    }
}
