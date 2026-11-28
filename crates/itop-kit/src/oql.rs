//! Port of `OQL.swift`.

/// A string literal for an OQL query: backslashes and single quotes are escaped.
pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The quoted pattern for `LIKE` that matches values containing `text` literally (iTop Wrap
/// addition: Swift put the text in `'%…%'` as it was, so a typed `%` or `_` was a wildcard and a
/// trailing `\` escaped the closing `%`).
///
/// iTop hands a LIKE pattern to MySQL, whose LIKE uses `\` as its default escape character:
/// `\%` is a literal `%`, `\_` a literal `_`, `\\` a literal `\`. So those three are escaped
/// for LIKE first, then the pattern is quoted as an OQL string (which doubles the backslashes
/// again; iTop's OQL parser undoes that). Relied on, not checked against a live iTop: that
/// iTop passes the pattern through unchanged and the server keeps MySQL's default escape
/// character (no `NO_BACKSLASH_ESCAPES` SQL mode).
pub fn like_contains(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len() + 2);
    pattern.push('%');
    for c in text.chars() {
        if matches!(c, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern.push('%');
    quote(&pattern)
}
