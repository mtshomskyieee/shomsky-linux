//! Clipping and title-diff helpers for pipeline context savings.

/// Cap a string to `max` Unicode scalars, appending a marker when clipped.
pub fn clip(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let clipped: String = text.chars().take(max).collect();
    format!("{clipped}\n…[clipped {count}→{max} chars]")
}

/// Cap stored step output on disk (bytes of UTF-8, best-effort).
pub const OUTPUT_CAP_BYTES: usize = 256 * 1024;

pub fn cap_output(text: &str) -> String {
    if text.len() <= OUTPUT_CAP_BYTES {
        return text.to_string();
    }
    // Cut on a char boundary.
    let mut end = OUTPUT_CAP_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[capped at {OUTPUT_CAP_BYTES} bytes]", &text[..end])
}

/// Normalize a topic title for comparison.
pub fn normalize_title(title: &str) -> String {
    title
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse `title<TAB>url` or `title,url` lines into `(title, url)` pairs.
pub fn parse_topic_rows(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (title, url) = if let Some((t, u)) = line.split_once('\t') {
            (t.trim(), u.trim())
        } else if let Some((t, u)) = line.split_once(',') {
            // CSV: title may contain commas only if quoted — keep simple split.
            (t.trim().trim_matches('"'), u.trim().trim_matches('"'))
        } else {
            continue;
        };
        if title.is_empty() || url.is_empty() {
            continue;
        }
        if title.eq_ignore_ascii_case("title") && url.eq_ignore_ascii_case("url") {
            continue;
        }
        out.push((title.to_string(), url.to_string()));
    }
    out
}

/// Titles already present in a store CSV / TSV body.
pub fn stored_titles(store_body: &str) -> std::collections::HashSet<String> {
    parse_topic_rows(store_body)
        .into_iter()
        .map(|(t, _)| normalize_title(&t))
        .collect()
}

/// Rows from `extract` whose normalized title is missing from `store`.
pub fn new_rows(extract: &str, store: &str) -> Vec<(String, String)> {
    let known = stored_titles(store);
    parse_topic_rows(extract)
        .into_iter()
        .filter(|(t, _)| !known.contains(&normalize_title(t)))
        .collect()
}

/// Format rows as CSV lines (`title,url`).
pub fn format_csv_rows(rows: &[(String, String)]) -> String {
    let mut lines = Vec::new();
    for (t, u) in rows {
        let title = if t.contains(',') || t.contains('"') {
            format!("\"{}\"", t.replace('"', "\"\""))
        } else {
            t.clone()
        };
        lines.push(format!("{title},{u}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_short() {
        assert_eq!(clip("hi", 10), "hi");
    }

    #[test]
    fn clip_long() {
        let s = "abcdefghij";
        let c = clip(s, 5);
        assert!(c.starts_with("abcde"));
        assert!(c.contains("clipped"));
    }

    #[test]
    fn new_rows_diff() {
        let extract = "Alpha\thttps://a.example\nBeta\thttps://b.example\n";
        let store = "title,url\nAlpha,https://a.example\n";
        let n = new_rows(extract, store);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].0, "Beta");
    }

    #[test]
    fn new_rows_empty_store() {
        let extract = "A\thttps://a\n";
        let n = new_rows(extract, "");
        assert_eq!(n.len(), 1);
    }
}
