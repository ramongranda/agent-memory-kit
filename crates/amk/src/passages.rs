//! Markdown excerpts and wikilinks from explicitly allowed notes.
use regex::Regex;
use unicode_casefold::UnicodeCaseFold;
fn fold(text: &str) -> String {
    text.case_fold().collect()
}
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::LazyLock};
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,6}\s+(.+)$").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap());
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\[([^\]\n]+)\]\]").unwrap());

fn sections(body: &str, mut visit: impl FnMut(&str, usize, &[&str])) {
    let lines: Vec<_> = body.lines().collect();
    let mut start = if lines.first() == Some(&"---") {
        lines[1..]
            .iter()
            .position(|l| *l == "---")
            .map_or(lines.len(), |i| i + 2)
    } else {
        0
    };
    let mut title = "Introduction";
    let mut fenced = false;
    let first_body_line = start;
    for i in first_body_line..=lines.len() {
        let line = lines.get(i).copied().unwrap_or("");
        let heading = (!fenced).then(|| HEADING.captures(line)).flatten();
        if heading.is_some() || i == lines.len() {
            let block = &lines[start..i];
            if let Some(first) = block.iter().position(|s| !s.trim().is_empty()) {
                let last = block.iter().rposition(|s| !s.trim().is_empty()).unwrap();
                visit(title, start + first + 1, &block[first..=last]);
            }
            if let Some(h) = heading {
                title = h.get(1).unwrap().as_str();
                start = i + 1;
            }
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
        }
    }
}

pub fn excerpt(body: &str, line: usize) -> Option<String> {
    let mut found = None;
    sections(body, |_, start, lines| {
        if (start..start + lines.len()).contains(&line) {
            found = Some(lines.join("\n").trim_end().chars().take(2400).collect());
        }
    });
    found
}

pub fn passage(body: &str, task: &str, overlap: bool) -> Option<Value> {
    let words: BTreeSet<_> = WORD
        .find_iter(task)
        .filter(|m| m.as_str().chars().count() > 2)
        .map(|m| fold(m.as_str()))
        .collect();
    let mut best = None;
    sections(body, |title, start, lines| {
        for (i, line) in lines.iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let text = if i + 1 == lines.len() {
                line.trim_end()
            } else {
                line
            };
            let terms = fold(&format!("{title} {text}"));
            let matched: BTreeSet<_> = WORD
                .find_iter(&terms)
                .map(|m| m.as_str())
                .filter(|w| words.contains(*w))
                .collect();
            let score = matched.len();
            if (!overlap || score > 0) && best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((
                    score,
                    json!({"section":title,"line":start+i,"text":text.chars().take(340).collect::<String>()}),
                ));
            }
        }
    });
    best.map(|(_, v)| v)
}

pub fn neighbours(body: &str, origin: &str, paths: &BTreeSet<String>) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    for m in LINK.captures_iter(body) {
        let name = m[1].split(['|', '#']).next().unwrap_or("").trim();
        if name.is_empty() || Path::new(name).is_absolute() || name.split('/').any(|p| p == "..") {
            continue;
        }
        let target = if name.ends_with(".md") {
            name.into()
        } else {
            format!("{name}.md")
        };
        let sibling = Path::new(origin).parent().unwrap().join(&target);
        let mut matches = paths
            .iter()
            .filter(|p| fold(p.rsplit('/').next().unwrap()) == fold(&target));
        if let Some(path) = sibling
            .to_str()
            .and_then(|p| paths.get(p))
            .or_else(|| paths.get(&target))
        {
            result.insert(path.clone());
        } else if !target.contains('/') {
            if let Some(one) = matches.next() {
                if matches.next().is_none() {
                    result.insert(one.clone());
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cited_unicode_passages_and_scope_limited_links() {
        let body = "---\ntitle: guide\n---\n# Notes\n\nIntro.\n## Details\n\n\nSelected Straße.";
        let hit = passage(body, "STRASSE", true).unwrap();
        assert_eq!(
            hit,
            json!({"line":10,"section":"Details","text":"Selected Straße."})
        );
        assert!(passage(body, "unrelated", true).is_none());
        let paths = [
            "Projects/A/intro.md",
            "Projects/A/notes/guide.md",
            "Projects/A/imports/guide.md",
        ]
        .map(str::to_string)
        .into();
        assert!(neighbours("[[guide]] [[../B/private]]", "Projects/A/intro.md", &paths).is_empty());
        assert_eq!(
            neighbours("[[guide|Guide]]", "Projects/A/notes/index.md", &paths),
            ["Projects/A/notes/guide.md".to_string()].into()
        );
    }
}
