// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! `#tags` and `[[wiki links]]` found in note text. Pure functions over decrypted text: the
//! results live in memory only (the tag list, backlinks and the graph are rebuilt after every
//! unlock and never written to disk). Locked notes are never read.
//!
//! Rules (the preview in `ui/md.js` follows the same ones):
//! * nothing inside fenced code blocks (```) or inline code (`...`) counts;
//! * a tag is `#` + letters/digits/`_`/`-`/`/`, at least one letter, up to 64 characters, at
//!   the start of the text or after a space or `(`; `#` followed by a space is a heading;
//! * a link is `[[Title]]` or `[[Title|shown text]]` on one line, the title up to 200 characters.

pub const MAX_TAG_CHARS: usize = 64;
pub const MAX_LINK_CHARS: usize = 200;
/// Work limits per note (a hostile note must not make indexing slow).
const MAX_PER_NOTE: usize = 1000;

/// Text outside code: fenced blocks dropped, inline code spans replaced by spaces.
fn prose_lines(body: &str) -> impl Iterator<Item = String> + '_ {
    let mut fenced = false;
    body.lines().filter_map(move |l| {
        if l.trim_start().starts_with("```") {
            fenced = !fenced;
            return None;
        }
        if fenced {
            return None;
        }
        let mut out = String::with_capacity(l.len());
        let mut in_code = false;
        for c in l.chars() {
            if c == '`' {
                in_code = !in_code;
                out.push(' ');
            } else if in_code {
                out.push(' ');
            } else {
                out.push(c);
            }
        }
        Some(out)
    })
}

fn tag_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == '/'
}

/// Tags in a note, in order of first appearance, without the `#`, deduplicated
/// case-insensitively (the first spelling is kept).
pub fn tags(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in prose_lines(body) {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let start_ok = i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(';
            if chars[i] == '#' && start_ok {
                let mut j = i + 1;
                while j < chars.len() && tag_char(chars[j]) && j - i <= MAX_TAG_CHARS {
                    j += 1;
                }
                let t: String = chars[i + 1..j].iter().collect();
                let t = t.trim_end_matches(['-', '/']).to_string();
                let ends_ok = j == chars.len() || !tag_char(chars[j]);
                if ends_ok
                    && !t.is_empty()
                    && t.chars().count() <= MAX_TAG_CHARS
                    && t.chars().any(|c| c.is_alphabetic())
                    && seen.insert(t.to_lowercase())
                {
                    out.push(t);
                    if out.len() >= MAX_PER_NOTE {
                        return out;
                    }
                }
                i = j.max(i + 1);
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Link targets (`[[Target]]` / `[[Target|text]]`), trimmed, in order, deduplicated.
pub fn links(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in prose_lines(body) {
        let mut rest = line.as_str();
        while let Some(a) = rest.find("[[") {
            let after = &rest[a + 2..];
            let Some(b) = after.find("]]") else { break };
            let inner = &after[..b];
            let target = inner.split('|').next().unwrap_or("").trim();
            if !target.is_empty()
                && !inner.contains(['[', ']']) // the shown text too, exactly like md.js
                && target.chars().count() <= MAX_LINK_CHARS
                && seen.insert(link_key(target))
            {
                out.push(target.to_string());
                if out.len() >= MAX_PER_NOTE {
                    return out;
                }
            }
            rest = &after[b + 2..];
        }
    }
    out
}

/// How titles are compared when resolving a link: Unicode-normalised, case-insensitive,
/// surrounding spaces ignored.
pub fn link_key(title: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    title.trim().nfkc().collect::<String>().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_follow_the_rules() {
        let b = "# Heading\nIdeas #work and #Work, #home/garden (#x1) #2024\n`#code` a#b\n```\n#fenced\n```\n#last";
        assert_eq!(tags(b), vec!["work", "home/garden", "x1", "last"]);
    }

    #[test]
    fn links_follow_the_rules() {
        let b = "See [[Alpha]] and [[ beta | the B note ]], [[Alpha]] again.\n`[[code]]`\n[[]] [[a\nb]]";
        assert_eq!(links(b), vec!["Alpha", "beta"]);
    }

    #[test]
    fn a_bracket_inside_a_link_is_not_a_link() {
        // found by fuzzing; the preview (md.js) refuses these too
        assert!(links("[[a]b]] [[c[d]] [[e|f]g]]").is_empty());
    }
}
