// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Importing notes from other apps. Every input is untrusted text chosen by the user; the
//! parsers never panic, never follow paths (folder names are only labels inside the vault)
//! and bound their work. Fuzzed in `crates/core/fuzz` (target `import_file`).
//!
//! Supported:
//! * Markdown / text files (`.md`, `.markdown`, `.txt`), optionally with YAML front matter
//!   (`title:`, `tags:`): Obsidian, Joplin ("Markdown + Front Matter" export), Bear, iA Writer,
//!   Apple Notes via an exporter, any folder of Markdown. `X.textbundle/text.md` becomes "X".
//! * Standard Notes backup (`.txt`/`.json` with `"items"`, decrypted backup).
//! * Simplenote export (`notes.json` with `"activeNotes"`).
//! * Google Keep (Google Takeout, one `.json` per note, with its photos).
//! * Drafts (JSON export: an array of drafts).
//! * Notion ("Markdown & CSV" export): the 32-hex page ids Notion adds to file and folder
//!   names are removed, and links between pages become `[[links]]`.
//!
//! Evernote (`.enex`), HTML (Notion, Zoho, OneNote web export, Evernote HTML), Day One and
//! `.zip` archives are converted to Markdown by the page (`ui/import.js`) and arrive here as
//! text.
//!
//! Links in a note to files of the same export (`![](assets/a.png)`, `[pdf](files/b.pdf)`,
//! Obsidian `![[a.png]]`) are returned as [`ImportedNote::refs`]; the page sends those files
//! and they become attachments (`Vault::attach_imported`). Links to other Markdown files of
//! the export become `[[note links]]`.

use crate::vault::{MAX_BODY_BYTES, MAX_NAME_CHARS};
use serde_json::Value;

/// Deepest folder path an import may create.
pub const MAX_IMPORT_DEPTH: usize = 16;
/// Most notes one file (a JSON backup) may produce.
pub const MAX_NOTES_PER_FILE: usize = 50_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedNote {
    /// Folder names from the outermost to the innermost (may be empty).
    pub folders: Vec<String>,
    pub title: String,
    pub body: String,
    /// Files of the same export this note links to: (the link text as written in `body`,
    /// the file's path from the root of the import). A path starting with `*/` is a bare
    /// file name (Obsidian `![[name]]`), to be found anywhere in the import.
    pub refs: Vec<(String, String)>,
}

/// Most file links kept per note.
pub const MAX_REFS_PER_NOTE: usize = 500;

fn clip(s: &str, n: usize) -> String {
    s.chars()
        .filter(|c| (*c as u32) >= 32 && *c as u32 != 127)
        .take(n)
        .collect::<String>()
        .trim()
        .to_string()
}

fn title_or_untitled(s: &str) -> String {
    let t = clip(s, MAX_NAME_CHARS);
    if t.is_empty() {
        "Untitled".to_string()
    } else {
        t
    }
}

/// Notion appends " <32 hex>" to every page's file and folder name: drop it.
fn strip_notion_id(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() > 33
        && b[b.len() - 33] == b' '
        && b[b.len() - 32..].iter().all(|c| c.is_ascii_hexdigit())
    {
        // the last 33 bytes are ASCII, so this is a character boundary
        s[..s.len() - 33].trim_end()
    } else {
        s
    }
}

/// Split a relative path into safe folder labels and the file name.
fn split_path(path: &str) -> (Vec<String>, String) {
    let parts: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .collect();
    let Some((file, dirs)) = parts.split_last() else {
        return (Vec::new(), String::new());
    };
    // clean first, then refuse "." / ".." (a control character could hide one)
    let mut folders: Vec<String> = dirs
        .iter()
        .map(|d| clip(strip_notion_id(d), MAX_NAME_CHARS))
        .filter(|d| !d.is_empty() && d != "." && d != "..")
        .collect();
    let mut file = file.to_string();
    // Bear / iA Writer TextBundle: Note.textbundle/text.md -> "Note"
    if let Some(last) = folders.last() {
        let b = last.as_bytes();
        if b.len() > 11
            && b[b.len() - 11..].eq_ignore_ascii_case(b".textbundle")
            && file.to_lowercase().starts_with("text.")
        {
            // the last 11 bytes are ASCII, so this is a character boundary
            file = last[..last.len() - 11].to_string() + ".md";
            folders.pop();
        }
    }
    folders.truncate(MAX_IMPORT_DEPTH);
    (folders, file)
}

fn stem(file: &str) -> &str {
    let s = match file.rfind('.') {
        Some(i) if i > 0 => &file[..i],
        _ => file,
    };
    strip_notion_id(s)
}

/// The folder of a file as written in its path (used to resolve its links), or `None` when
/// the path climbs out of the import.
fn raw_dir(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = path
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .map(String::from)
        .collect();
    parts.pop();
    parts
}

/// Resolve a relative link against a folder; `None` if it leaves the import.
fn resolve(dir: &[String], rel: &str) -> Option<String> {
    let mut out: Vec<&str> = dir.iter().map(|s| s.as_str()).collect();
    if out.contains(&"..") {
        return None;
    }
    for seg in rel.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            s => out.push(s),
        }
    }
    if out.is_empty() || out.len() > 64 {
        return None;
    }
    Some(out.join("/"))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A link target that points at a file of the export (not a web address, anchor or the
/// vault's own attachments).
fn local_target(t: &str) -> Option<String> {
    let t = t.trim();
    let t = t
        .strip_prefix('<')
        .and_then(|x| x.strip_suffix('>'))
        .unwrap_or(t);
    let lower = t.to_ascii_lowercase();
    if t.is_empty()
        || t.len() > 1000
        || t.starts_with(['#', '/', '\\'])
        || lower.contains("://")
        || ["mailto:", "data:", "attachment:", "tel:", "javascript:"]
            .iter()
            .any(|p| lower.starts_with(p))
    {
        return None;
    }
    let t = t.split(['?', '#']).next().unwrap_or("");
    let d = percent_decode(t);
    if d.is_empty() || d.contains(['\n', '\r']) {
        None
    } else {
        Some(d)
    }
}

/// A link to another note of the export (Markdown, or an HTML page that was converted).
fn is_md(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    [".md", ".markdown", ".html", ".htm"]
        .iter()
        .any(|x| l.ends_with(x))
}

/// Rewrite links between Markdown files to `[[note links]]` and collect links to other
/// files of the export. Code blocks are left as they are.
fn links_and_refs(body: &str, dir: &[String]) -> (String, Vec<(String, String)>) {
    let mut out = String::with_capacity(body.len());
    let mut refs: Vec<(String, String)> = Vec::new();
    let mut fenced = false;
    for line in body.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced
            || line.trim_start().starts_with("```")
            || !(line.contains("](") || line.contains("![["))
        {
            out.push_str(line);
            continue;
        }
        let mut rest = line;
        while !rest.is_empty() {
            // Obsidian embed ![[file]] or ![[file|size]]
            let embed = rest.find("![[");
            let link = rest.find("](");
            match (embed, link) {
                (Some(e), l) if l.map_or(true, |l| e < l) => {
                    let after = &rest[e + 3..];
                    if let Some(end) = after.find("]]") {
                        let inner = &after[..end];
                        let name = inner.split('|').next().unwrap_or("").trim();
                        let has_ext = name
                            .rsplit_once('.')
                            .is_some_and(|(_, x)| (1..=5).contains(&x.len()));
                        if !name.is_empty()
                            && has_ext
                            && !is_md(name)
                            && !name.contains(['[', ']'])
                            && refs.len() < MAX_REFS_PER_NOTE
                        {
                            let file = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
                            if !file.is_empty() && file != "." && file != ".." {
                                refs.push((name.to_string(), format!("*/{file}")));
                            }
                        }
                        out.push_str(&rest[..e + 3 + end + 2]);
                        rest = &after[end + 2..];
                    } else {
                        out.push_str(rest);
                        rest = "";
                    }
                }
                (_, Some(l)) => {
                    let label_start = rest[..l].rfind('[');
                    let after = &rest[l + 2..];
                    let Some(close) = after.find(')') else {
                        out.push_str(rest);
                        break;
                    };
                    let raw = &after[..close];
                    // `](path "title")`: the path is the first part
                    let target = if raw.starts_with('<') {
                        raw.split_inclusive('>').next().unwrap_or(raw)
                    } else {
                        raw.split(' ').next().unwrap_or(raw)
                    };
                    let image =
                        label_start.is_some_and(|i| i > 0 && rest.as_bytes()[i - 1] == b'!');
                    match (label_start, local_target(target)) {
                        (Some(ls), Some(path)) if !image && is_md(&path) => {
                            // a link to another note of the export -> [[Title]]
                            let label = &rest[ls + 1..l];
                            let file = path.rsplit('/').next().unwrap_or(&path);
                            let title = title_or_untitled(stem(file));
                            out.push_str(&rest[..ls]);
                            if label.trim().is_empty() || label.trim() == title {
                                out.push_str(&format!("[[{title}]]"));
                            } else {
                                out.push_str(&format!(
                                    "[[{title}|{}]]",
                                    label.replace(['[', ']', '|'], "")
                                ));
                            }
                        }
                        (Some(_), Some(path)) => {
                            if let Some(res) = resolve(dir, &path) {
                                if refs.len() < MAX_REFS_PER_NOTE
                                    && !refs.iter().any(|r| r.0 == target)
                                {
                                    refs.push((target.to_string(), res));
                                }
                            }
                            out.push_str(&rest[..l + 2 + close + 1]);
                        }
                        _ => out.push_str(&rest[..l + 2 + close + 1]),
                    }
                    rest = &after[close + 1..];
                }
                _ => {
                    out.push_str(rest);
                    rest = "";
                }
            }
        }
    }
    (out, refs)
}

fn ext(file: &str) -> String {
    match file.rfind('.') {
        Some(i) => file[i + 1..].to_lowercase(),
        None => String::new(),
    }
}

fn fit_body(b: String) -> Option<String> {
    if b.len() > MAX_BODY_BYTES {
        None
    } else {
        Some(b)
    }
}

/// Strip YAML front matter; returns (title, tags, rest). Only simple `key: value` lines and
/// `tags: [a, b]` / `- a` lists are read; everything else in the block is ignored.
fn front_matter(text: &str) -> (Option<String>, Vec<String>, &str) {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (None, Vec::new(), text);
    };
    let mut end = None;
    let mut pos = 0;
    for (n, line) in rest.split_inclusive('\n').enumerate() {
        if n > 200 {
            break;
        }
        if line.trim_end() == "---" || line.trim_end() == "..." {
            end = Some((pos, pos + line.len()));
            break;
        }
        pos += line.len();
    }
    let Some((head_end, body_start)) = end else {
        return (None, Vec::new(), text);
    };
    let head = &rest[..head_end];
    let (mut title, mut tags, mut in_tags) = (None, Vec::new(), false);
    for line in head.lines() {
        let t = line.trim();
        if in_tags {
            if let Some(item) = t.strip_prefix("- ") {
                tags.push(item.trim().trim_matches(['"', '\'']).to_string());
                continue;
            }
            in_tags = false;
        }
        if let Some(v) = t.strip_prefix("title:") {
            title = Some(v.trim().trim_matches(['"', '\'']).to_string());
        } else if let Some(v) = t.strip_prefix("tags:") {
            let v = v.trim();
            if v.is_empty() {
                in_tags = true;
            } else {
                tags.extend(
                    v.trim_matches(['[', ']'])
                        .split(',')
                        .map(|x| x.trim().trim_matches(['"', '\'']).to_string()),
                );
            }
        }
    }
    tags.retain(|t| !t.is_empty() && !t.contains(char::is_whitespace));
    tags.truncate(100);
    (title, tags, &rest[body_start..])
}

fn with_tags(body: &str, tags: &[String]) -> String {
    if tags.is_empty() {
        return body.to_string();
    }
    let line: Vec<String> = tags
        .iter()
        .map(|t| format!("#{}", t.trim_start_matches('#')))
        .collect();
    format!("{}\n\n{}", body.trim_end(), line.join(" "))
}

/// Parse one file. Returns the notes it holds and how many entries were skipped
/// (too large, empty, or unreadable). An unrecognised file yields `(vec![], 1)`.
pub fn parse_file(path: &str, text: &str) -> (Vec<ImportedNote>, usize) {
    let (folders, file) = split_path(path);
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match ext(&file).as_str() {
        "md" | "markdown" | "mdown" | "txt" | "text" => {
            if ext(&file) == "txt" && text.trim_start().starts_with('{') {
                if let Some(r) = parse_json(&folders, text, &raw_dir(path)) {
                    return r;
                }
            }
            let (fm_title, tags, rest) = front_matter(text);
            let title = title_or_untitled(fm_title.as_deref().unwrap_or(stem(&file)));
            let (rest, refs) = links_and_refs(rest, &raw_dir(path));
            match fit_body(with_tags(&rest, &tags)) {
                Some(body) => (
                    vec![ImportedNote {
                        folders,
                        title,
                        body,
                        refs,
                    }],
                    0,
                ),
                None => (Vec::new(), 1),
            }
        }
        "json" => parse_json(&folders, text, &raw_dir(path)).unwrap_or((Vec::new(), 1)),
        _ => (Vec::new(), 1),
    }
}

fn parse_json(
    folders: &[String],
    text: &str,
    dir: &[String],
) -> Option<(Vec<ImportedNote>, usize)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let mut out = Vec::new();
    let skipped = std::cell::Cell::new(0usize);
    let push = |title: String, body: String, out: &mut Vec<ImportedNote>| {
        if out.len() >= MAX_NOTES_PER_FILE {
            skipped.set(skipped.get() + 1);
            return;
        }
        match fit_body(body) {
            Some(body) => out.push(ImportedNote {
                folders: folders.to_vec(),
                title: title_or_untitled(&title),
                body,
                refs: Vec::new(),
            }),
            None => skipped.set(skipped.get() + 1),
        }
    };
    let str_tags = |t: Option<&Value>| -> Vec<String> {
        t.and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .map(|t| t.trim().replace(char::is_whitespace, "-"))
                    .filter(|t| !t.is_empty())
                    .take(100)
                    .collect()
            })
            .unwrap_or_default()
    };
    if let Some(drafts) = v.as_array() {
        // Drafts: [{"content": "...", "tags": [...]}, ...]; the first line is the title
        if !drafts
            .iter()
            .any(|d| d.get("content").is_some_and(|c| c.is_string()))
        {
            return None;
        }
        for d in drafts {
            let Some(content) = d.get("content").and_then(|c| c.as_str()) else {
                skipped.set(skipped.get() + 1);
                continue;
            };
            if d.get("folder").and_then(|f| f.as_i64()) == Some(10000) {
                continue; // Drafts' trash
            }
            let (first, rest) = content.split_once('\n').unwrap_or((content, ""));
            let title = first.trim().trim_start_matches('#').trim().to_string();
            push(
                title,
                with_tags(rest.trim_start_matches('\n'), &str_tags(d.get("tags"))),
                &mut out,
            );
        }
        return Some((out, skipped.get()));
    }
    let o = v.as_object()?;
    if let Some(items) = o.get("items").and_then(|i| i.as_array()) {
        // Standard Notes (decrypted backup)
        for it in items {
            let Some(m) = it.as_object() else { continue };
            if m.get("content_type").and_then(|c| c.as_str()) != Some("Note")
                || m.get("deleted").and_then(|d| d.as_bool()) == Some(true)
            {
                continue;
            }
            let Some(c) = m.get("content").and_then(|c| c.as_object()) else {
                skipped.set(skipped.get() + 1);
                continue;
            };
            if c.get("trashed").and_then(|t| t.as_bool()) == Some(true) {
                continue;
            }
            let title = c.get("title").and_then(|t| t.as_str()).unwrap_or("");
            let body = c.get("text").and_then(|t| t.as_str()).unwrap_or("");
            push(title.to_string(), body.to_string(), &mut out);
        }
        return Some((out, skipped.get()));
    }
    if let Some(notes) = o.get("activeNotes").and_then(|n| n.as_array()) {
        // Simplenote: the first line is the title
        for n in notes {
            let content = n.get("content").and_then(|c| c.as_str()).unwrap_or("");
            let (first, rest) = content.split_once('\n').unwrap_or((content, ""));
            let tags: Vec<String> = n
                .get("tags")
                .and_then(|t| t.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .filter(|t| !t.is_empty() && !t.contains(char::is_whitespace))
                        .take(100)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            let title = first.trim().trim_start_matches('#').trim().to_string();
            push(
                title,
                with_tags(rest.trim_start_matches('\n'), &tags),
                &mut out,
            );
        }
        return Some((out, skipped.get()));
    }
    if o.contains_key("textContent") || o.contains_key("listContent") {
        // Google Keep (Takeout)
        if o.get("isTrashed").and_then(|t| t.as_bool()) == Some(true) {
            return Some((out, 0));
        }
        let title = o.get("title").and_then(|t| t.as_str()).unwrap_or("");
        let mut body = o
            .get("textContent")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(list) = o.get("listContent").and_then(|l| l.as_array()) {
            for item in list.iter().take(10_000) {
                let t = item.get("text").and_then(|t| t.as_str()).unwrap_or("");
                let done = item.get("isChecked").and_then(|c| c.as_bool()) == Some(true);
                body.push_str(&format!(
                    "\n- [{}] {}",
                    if done { "x" } else { " " },
                    t.replace('\n', " ")
                ));
            }
        }
        let labels: Vec<String> = o
            .get("labels")
            .and_then(|l| l.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.get("name").and_then(|n| n.as_str()))
                    .map(|n| n.replace(char::is_whitespace, "-"))
                    .filter(|n| !n.is_empty())
                    .take(100)
                    .collect()
            })
            .unwrap_or_default();
        // photos and drawings saved next to the .json
        let mut refs = Vec::new();
        if let Some(atts) = o.get("attachments").and_then(|a| a.as_array()) {
            for a in atts.iter().take(MAX_REFS_PER_NOTE) {
                let Some(fp) = a.get("filePath").and_then(|f| f.as_str()) else {
                    continue;
                };
                let fp = fp.replace(['(', ')', '\n'], "");
                if let Some(res) = resolve(dir, &fp) {
                    body.push_str(&format!("\n\n![]({fp})"));
                    refs.push((fp.clone(), res));
                }
            }
        }
        push(
            title.to_string(),
            with_tags(body.trim_start(), &labels),
            &mut out,
        );
        if let Some(n) = out.last_mut() {
            n.refs = refs;
        }
        return Some((out, skipped.get()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_never_escape() {
        let (n, s) = parse_file("../../etc/x/../Note.md", "hi");
        assert_eq!(s, 0);
        assert_eq!(n[0].folders, vec!["etc", "x"]);
        assert_eq!(n[0].title, "Note");
    }

    #[test]
    fn dot_folders_hidden_by_control_characters_are_dropped() {
        // found by fuzzing: ".\u{1}" became "." after cleaning
        let (n, _) = parse_file(".\u{1}/..\u{7f}/x.md", "a");
        assert!(n[0].folders.is_empty(), "{:?}", n[0].folders);
    }

    #[test]
    fn notion_ids_are_removed_and_page_links_become_note_links() {
        let id = "0123456789abcdef0123456789abcdef";
        let (n, _) = parse_file(
            &format!("Export/Projects {id}/Roadmap {id}.md"),
            &format!("See [Budget](Budget%20{id}.md), [x](Other%20{id}.md#part) and ![](Roadmap%20{id}/chart.png)"),
        );
        assert_eq!(n[0].folders, vec!["Export", "Projects"]);
        assert_eq!(n[0].title, "Roadmap");
        assert_eq!(
            n[0].body,
            format!("See [[Budget]], [[Other|x]] and ![](Roadmap%20{id}/chart.png)")
        );
        assert_eq!(
            n[0].refs,
            vec![(
                format!("Roadmap%20{id}/chart.png"),
                format!("Export/Projects {id}/Roadmap {id}/chart.png")
            )]
        );
    }

    #[test]
    fn file_links_are_found_but_web_links_code_and_escapes_are_not() {
        let b = "![a](../_resources/a.png \"t\") [doc](<files/my doc.pdf>) ![[pic.jpg|200]] [w](https://x.org/a.png) [m](mailto:a@b) ![up](../../../etc/passwd)\n```\n![c](c.png)\n```\n";
        let (n, _) = parse_file("Vault/Notes/n.md", b);
        let refs: Vec<&str> = n[0].refs.iter().map(|r| r.1.as_str()).collect();
        assert_eq!(
            refs,
            vec![
                "Vault/_resources/a.png",
                "Vault/Notes/files/my doc.pdf",
                "*/pic.jpg"
            ]
        );
        assert_eq!(n[0].body, b, "links to files are left for attach_imported");
    }

    #[test]
    fn an_embed_without_a_file_name_is_not_a_file_link() {
        // found by fuzzing: ![[x/]] gave the empty name "*/"
        for b in ["![[x/.png]]", "![[a/]]", "![[..]]", "![[ /.. ]]"] {
            let (n, _) = parse_file("n.md", b);
            assert!(
                n[0].refs
                    .iter()
                    .all(|r| r.1.len() > 2 && !r.1.ends_with('/')),
                "{b}: {:?}",
                n[0].refs
            );
        }
    }

    #[test]
    fn keep_photos_and_drafts() {
        let (n, _) = parse_file(
            "Takeout/Keep/a.json",
            r#"{"title":"T","textContent":"x","attachments":[{"filePath":"a.jpg","mimetype":"image/jpeg"}]}"#,
        );
        assert_eq!(
            n[0].refs,
            vec![("a.jpg".to_string(), "Takeout/Keep/a.jpg".to_string())]
        );
        assert!(n[0].body.ends_with("![](a.jpg)"));
        let (d, _) = parse_file(
            "drafts.json",
            r#"[{"content":"First\nbody","tags":["work"]},{"content":"Gone","folder":10000},{"x":1}]"#,
        );
        assert_eq!(d.len(), 1);
        assert_eq!(
            (d[0].title.as_str(), d[0].body.as_str()),
            (
                "First",
                "body

#work"
            )
        );
    }

    #[test]
    fn front_matter_title_and_tags() {
        let (n, _) = parse_file(
            "a.md",
            "---\ntitle: \"Real title\"\ntags:\n  - one\n  - two\n---\nBody",
        );
        assert_eq!(n[0].title, "Real title");
        assert_eq!(n[0].body, "Body\n\n#one #two");
    }
}
