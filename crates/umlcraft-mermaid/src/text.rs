//! Reading the texts of Mermaid statements.

/// Whether a line says nothing: empty or a comment.
pub(crate) fn is_blank(line: &str) -> bool {
    let line = line.trim();
    line.is_empty() || line.starts_with("%%")
}

/// What follows `word` at the start of `line`, if it starts with that word.
pub(crate) fn keyword<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(word)?;
    match rest.chars().next() {
        None => Some(""),
        Some(c) if c.is_whitespace() || c == ':' => Some(rest.trim_start_matches(':').trim()),
        Some(_) => None,
    }
}

/// A text as Mermaid shows it: without the quotes and backticks of a string or a Markdown
/// string, with `<br>` as a line break and the entities Mermaid knows decoded.
pub(crate) fn label(text: &str) -> String {
    let mut t = text.trim();
    for (open, close) in [("\"`", "`\""), ("\"", "\""), ("`", "`")] {
        if t.len() >= open.len() + close.len() && t.starts_with(open) && t.ends_with(close) {
            t = &t[open.len()..t.len() - close.len()];
            break;
        }
    }
    let mut out = t.to_owned();
    for br in ["<br/>", "<br />", "<br>", "<BR>", "<BR/>"] {
        out = out.replace(br, "\n");
    }
    for (entity, c) in
        [("#quot;", "\""), ("#amp;", "&"), ("#lt;", "<"), ("#gt;", ">"), ("#35;", "#")]
    {
        out = out.replace(entity, c);
    }
    out.trim().to_owned()
}

/// `text` split at the first `c` outside double quotes.
pub(crate) fn split_unquoted(text: &str, c: char) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, ch) in text.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            _ if ch == c && !quoted => return Some((&text[..i], &text[i + c.len_utf8()..])),
            _ => {}
        }
    }
    None
}

/// Mermaid's generic types `List~int~` written as UML writes them, `List<int>`.
/// A `~` between a name and the type it takes opens, any other closes: `Map~K, List~V~~`.
pub(crate) fn generics(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || *c == '_');
    chars
        .iter()
        .enumerate()
        .map(|(i, &c)| match c {
            '~' if word(i.checked_sub(1).and_then(|p| chars.get(p))) && word(chars.get(i + 1)) => {
                '<'
            }
            '~' => '>',
            c => c,
        })
        .collect()
}

/// Whether `name` can be the id of a node: one word, as Mermaid's ids are.
pub(crate) fn is_id(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| c.is_whitespace() || "\"{}[]()<>:;,|".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_lose_their_quotes_and_break_at_br() {
        assert_eq!(label(" \"a<br>b\" "), "a\nb");
        assert_eq!(label("\"`**bold**`\""), "**bold**");
        assert_eq!(label("say #quot;hi#quot;"), "say \"hi\"");
    }

    #[test]
    fn splitting_skips_quotes() {
        assert_eq!(split_unquoted("A \"x:y\" : z", ':'), Some(("A \"x:y\" ", " z")));
        assert_eq!(generics("Map~K, List~V~~"), "Map<K, List<V>>");
        assert_eq!(generics("List~int~"), "List<int>");
    }
}
