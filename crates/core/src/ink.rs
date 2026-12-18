// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Drawings in notes: ```` ```drawing ```` blocks in a note's Markdown. The interface draws them
//! (`ui/ink.js`, which describes the format); here they are read for two things:
//! * **export**: each drawing becomes an SVG file beside the note and an image link in its text,
//!   so other Markdown apps (Obsidian …) show it. The SVG keeps the block's text in its
//!   `<metadata>`, so nothing is lost;
//! * **search**: the strokes' encoded points are not words, so search skips them.
//!
//! A drawing lives in the note's own text, so it is encrypted, kept in saved versions and synced
//! like the rest of it. Pure functions over decrypted text; every input is bounded.
use std::borrow::Cow;
use std::fmt::Write as _;

const MIN_W: u32 = 100;
const MAX_W: u32 = 4000;
const MIN_H: u32 = 100;
const MAX_H: u32 = 8000;
const MAX_STROKES: usize = 5000;
const MAX_POINTS: usize = 20_000;
/// Most drawings one note's export turns into SVG files.
const MAX_PER_NOTE: usize = 200;

/// One point: x, y and, with pen pressure, 0..=100.
pub type Point = (i64, i64, Option<i64>);

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// `k` ink, `b` blue, `r` red, `g` green, `o` orange
    pub color: char,
    pub width: f64,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub w: u32,
    pub h: u32,
    pub id: String,
    pub strokes: Vec<Stroke>,
}

/// The colours of an exported drawing (as in the interface's light theme).
fn hex(c: char) -> &'static str {
    match c {
        'b' => "#2563eb",
        'r' => "#dc2626",
        'g' => "#16a34a",
        'o' => "#ea580c",
        _ => "#1f2328",
    }
}

fn b64_val(c: u8) -> Option<u32> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'-' => 62,
        b'_' => 63,
        _ => return None,
    } as u32)
}

/// base64url (no padding) of zigzag varints, back to numbers; at most `max` of them.
pub fn decode(s: &str, max: usize) -> Option<Vec<i64>> {
    let s = s.as_bytes();
    if s.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(s.len() * 3 / 4);
    for q in s.chunks(4) {
        let v: Vec<u32> = q.iter().map(|&c| b64_val(c)).collect::<Option<_>>()?;
        bytes.push(((v[0] << 2) | (v[1] >> 4)) as u8);
        if v.len() > 2 {
            bytes.push((((v[1] & 15) << 4) | (v[2] >> 2)) as u8);
        }
        if v.len() > 3 {
            bytes.push((((v[2] & 3) << 6) | v[3]) as u8);
        }
    }
    let mut out = Vec::new();
    let (mut z, mut shift) = (0u64, 0u32);
    for b in bytes {
        z |= u64::from(b & 127) << shift;
        if b & 128 != 0 {
            shift += 7;
            if shift > 28 {
                return None;
            }
            continue;
        }
        let n = if z % 2 == 1 {
            -((z as i64 + 1) / 2)
        } else {
            (z / 2) as i64
        };
        out.push(n);
        if out.len() > max {
            return None;
        }
        z = 0;
        shift = 0;
    }
    (shift == 0).then_some(out)
}

fn is_b64(s: &str) -> bool {
    s.bytes().all(|c| b64_val(c).is_some())
}

/// A drawing from a block's text (without its fences). Strokes that cannot be read are left out;
/// `None` when the header is not a drawing's.
pub fn parse(code: &str) -> Option<Drawing> {
    let mut lines = code.lines();
    let head: Vec<&str> = lines.next()?.split_whitespace().collect();
    if head.len() != 4 || head[0] != "v1" {
        return None;
    }
    let (w, h): (u32, u32) = (head[1].parse().ok()?, head[2].parse().ok()?);
    let id = head[3];
    if !(MIN_W..=MAX_W).contains(&w)
        || !(MIN_H..=MAX_H).contains(&h)
        || id.len() != 8
        || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    // (colour, width, pressure, data)
    let mut raw: Vec<(char, f64, bool, String)> = Vec::new();
    for l in lines {
        let t: Vec<&str> = l.split_whitespace().collect();
        match t.as_slice() {
            ["+", d] if is_b64(d) => {
                if let Some(r) = raw.last_mut() {
                    r.3.push_str(d);
                }
            }
            [c, wd, p, d]
                if c.len() == 1
                    && "kbrgo".contains(*c)
                    && (*p == "p" || *p == "-")
                    && is_b64(d) =>
            {
                let Ok(width) = wd.parse::<f64>() else {
                    continue;
                };
                if !width.is_finite() {
                    continue;
                }
                raw.push((
                    c.chars().next().unwrap_or('k'),
                    width.clamp(0.5, 40.0),
                    *p == "p",
                    d.to_string(),
                ));
            }
            _ => {}
        }
        if raw.len() > MAX_STROKES {
            break;
        }
    }
    let mut strokes = Vec::new();
    let mut total = 0usize;
    for (color, width, pressure, data) in raw {
        let step = if pressure { 3 } else { 2 };
        let Some(n) = decode(&data, (MAX_POINTS - total) * 3) else {
            continue;
        };
        if n.is_empty() || n.len() % step != 0 {
            continue;
        }
        let (mut x, mut y, mut f) = (0i64, 0i64, 0i64);
        let points: Vec<Point> = n
            .chunks(step)
            .map(|c| {
                x += c[0];
                y += c[1];
                if pressure {
                    f += c[2];
                    (x, y, Some(f.clamp(0, 100)))
                } else {
                    (x, y, None)
                }
            })
            .collect();
        total += points.len();
        strokes.push(Stroke {
            color,
            width,
            points,
        });
    }
    Some(Drawing {
        w,
        h,
        id: id.to_string(),
        strokes,
    })
}

/// A number for path data: one decimal at most.
fn n1(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r:.1}")
    }
}

/// One stroke as SVG path data, as `ui/ink.js` draws it: a smoothed line (no pressure), or the
/// outline of a line whose width follows the pen's pressure, to fill.
pub fn path(s: &Stroke) -> String {
    let p = &s.points;
    let mut d = String::new();
    if p.is_empty() {
        return d;
    }
    let pt = |x: f64, y: f64| format!("{} {}", n1(x), n1(y));
    let xy = |i: usize| (p[i].0 as f64, p[i].1 as f64);
    if p[0].2.is_none() {
        let (x0, y0) = xy(0);
        let _ = write!(d, "M{}", pt(x0, y0));
        if p.len() == 1 {
            d.push_str("l0.01 0");
            return d;
        }
        for i in 1..p.len() - 1 {
            let (a, b) = (xy(i), xy(i + 1));
            let _ = write!(
                d,
                "Q{} {}",
                pt(a.0, a.1),
                pt((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
            );
        }
        let z = xy(p.len() - 1);
        let _ = write!(d, "L{}", pt(z.0, z.1));
        return d;
    }
    let pr: Vec<f64> = p.iter().map(|q| q.2.unwrap_or(50) as f64).collect();
    let last = p.len() - 1;
    let r: Vec<f64> = (0..p.len())
        .map(|i| {
            let (a, b, c) = (pr[i.saturating_sub(1)], pr[i], pr[(i + 1).min(last)]);
            s.width / 2.0 * (0.3 + 1.4 * ((a + 2.0 * b + c) / 4.0) / 100.0)
        })
        .collect();
    if p.len() == 1 {
        let (x, y) = xy(0);
        let q = n1(r[0].max(0.3));
        let q2: f64 = q.parse().unwrap_or(0.3);
        let _ = write!(
            d,
            "M{}a{q} {q} 0 1 0 {} 0a{q} {q} 0 1 0 {} 0Z",
            pt(x - q2, y),
            n1(2.0 * q2),
            n1(-2.0 * q2)
        );
        return d;
    }
    let (mut l, mut rr) = (Vec::new(), Vec::new());
    for (i, ri) in r.iter().enumerate() {
        let (a, b) = (xy(i.saturating_sub(1)), xy((i + 1).min(last)));
        let (mut dx, mut dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        let len = if len == 0.0 { 1.0 } else { len };
        dx /= len;
        dy /= len;
        let (x, y) = xy(i);
        l.push((x - dy * ri, y + dx * ri));
        rr.push((x + dy * ri, y - dx * ri));
    }
    let (end, start) = (n1(r[last].max(0.3)), n1(r[0].max(0.3)));
    let _ = write!(d, "M{}", pt(l[0].0, l[0].1));
    for q in &l[1..] {
        let _ = write!(d, "L{}", pt(q.0, q.1));
    }
    let _ = write!(d, "A{end} {end} 0 0 1 {}", pt(rr[last].0, rr[last].1));
    for q in rr[..last].iter().rev() {
        let _ = write!(d, "L{}", pt(q.0, q.1));
    }
    let _ = write!(d, "A{start} {start} 0 0 1 {}Z", pt(l[0].0, l[0].1));
    d
}

fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// A drawing as a standalone SVG file (white background, so it reads in dark viewers too).
/// `source` (the block's text) is kept in `<metadata>`.
pub fn to_svg(d: &Drawing, source: &str) -> String {
    let mut o = String::new();
    let _ = write!(
        o,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\n\
         <metadata id=\"ctrlaltnotes-drawing\">{}</metadata>\n\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\n",
        xml_escape(source),
        w = d.w,
        h = d.h
    );
    for s in &d.strokes {
        let dd = path(s);
        if s.points.first().is_some_and(|p| p.2.is_some()) {
            let _ = writeln!(o, "<path d=\"{dd}\" fill=\"{}\"/>", hex(s.color));
        } else {
            let _ = writeln!(
                o,
                "<path d=\"{dd}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" \
                 stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
                hex(s.color),
                n1(s.width)
            );
        }
    }
    o.push_str("</svg>\n");
    o
}

/// A fence line opening a drawing: (indent, fence) when it is one.
fn opening(l: &str) -> Option<(&str, &str)> {
    let ind = l.len() - l.trim_start_matches(' ').len();
    if ind > 3 {
        return None;
    }
    let rest = &l[ind..];
    let ch = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = rest.len() - rest.trim_start_matches(ch).len();
    if n < 3 || rest[n..].trim() != "drawing" {
        return None;
    }
    Some((&l[..ind], &rest[..n]))
}

fn closes(l: &str, fence: &str) -> bool {
    let ind = l.len() - l.trim_start_matches(' ').len();
    let ch = fence.chars().next().unwrap_or('`');
    let rest = &l[ind..];
    let n = rest.len() - rest.trim_start_matches(ch).len();
    ind <= 3 && n >= fence.len() && rest[n..].trim().is_empty()
}

/// The drawing blocks of a note: (first line, last line, text between the fences).
fn blocks(lines: &[&str]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut other: Option<(char, usize)> = None; // inside another fenced block
    while i < lines.len() {
        let l = lines[i];
        if let Some((ch, n)) = other {
            let rest = l.trim_start_matches(' ');
            let k = rest.len() - rest.trim_start_matches(ch).len();
            if k >= n && rest[k..].trim().is_empty() {
                other = None;
            }
            i += 1;
            continue;
        }
        if let Some((_, fence)) = opening(l) {
            let mut j = i + 1;
            while j < lines.len() && !closes(lines[j], fence) {
                j += 1;
            }
            out.push((i, j.min(lines.len() - 1), lines[i + 1..j].join("\n")));
            i = j + 1;
            continue;
        }
        let rest = l.trim_start_matches(' ');
        if l.len() - rest.len() <= 3 {
            for ch in ['`', '~'] {
                let k = rest.len() - rest.trim_start_matches(ch).len();
                if k >= 3 {
                    other = Some((ch, k));
                }
            }
        }
        i += 1;
    }
    out
}

/// The note's text with the drawings' encoded strokes left out (for search).
pub fn searchable(md: &str) -> Cow<'_, str> {
    if !md.contains("drawing") {
        return Cow::Borrowed(md);
    }
    let lines: Vec<&str> = md.lines().collect();
    let found = blocks(&lines);
    if found.is_empty() {
        return Cow::Borrowed(md);
    }
    let mut skip = vec![false; lines.len()];
    for (a, b, _) in &found {
        for s in skip.iter_mut().take(b + 1).skip(*a) {
            *s = true;
        }
    }
    Cow::Owned(
        lines
            .iter()
            .zip(skip)
            .filter(|(_, s)| !s)
            .map(|(l, _)| *l)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// For export: the note's text with each drawing replaced by an image link to
/// `drawing:<id>` (the caller turns that into the SVG file's path), and the SVG files
/// (id, contents). Blocks that are not drawings stay as they are.
pub fn export(md: &str) -> (String, Vec<(String, String)>) {
    if !md.contains("drawing") {
        return (md.to_string(), Vec::new());
    }
    let lines: Vec<&str> = md.lines().collect();
    let mut files: Vec<(String, String)> = Vec::new();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut at = 0;
    for (a, b, code) in blocks(&lines) {
        let Some(d) = parse(&code) else { continue };
        if files.len() >= MAX_PER_NOTE || files.iter().any(|(id, _)| *id == d.id) {
            continue;
        }
        out.extend(lines[at..a].iter().map(|l| l.to_string()));
        let (ind, _) = opening(lines[a]).unwrap_or(("", ""));
        out.push(format!("{ind}![Drawing](drawing:{})", d.id));
        files.push((d.id.clone(), to_svg(&d, &code)));
        at = b + 1;
    }
    out.extend(lines[at.min(lines.len())..].iter().map(|l| l.to_string()));
    let mut body = out.join("\n");
    if md.ends_with('\n') {
        body.push('\n');
    }
    (body, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encoded the way ui/ink.js does it.
    fn encode(nums: &[i64]) -> String {
        let mut bytes = Vec::new();
        for &n in nums {
            let mut z = if n >= 0 { n * 2 } else { -n * 2 - 1 } as u64;
            while z >= 128 {
                bytes.push((z % 128) as u8 | 128);
                z /= 128;
            }
            bytes.push(z as u8);
        }
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut o = String::new();
        for c in bytes.chunks(3) {
            let (a, b, cc) = (
                c[0] as usize,
                c.get(1).copied().unwrap_or(0) as usize,
                c.get(2).copied().unwrap_or(0) as usize,
            );
            o.push(A[a >> 2] as char);
            o.push(A[((a & 3) << 4) | (b >> 4)] as char);
            if c.len() > 1 {
                o.push(A[((b & 15) << 2) | (cc >> 6)] as char);
            }
            if c.len() > 2 {
                o.push(A[cc & 63] as char);
            }
        }
        o
    }

    #[test]
    fn decodes_what_the_interface_writes() {
        let nums = [0, 1, -1, 63, -64, 64, 300, -12345, 999_999];
        assert_eq!(decode(&encode(&nums), 100).unwrap(), nums);
        // the same bytes ui/ink.js gives for [1, 2, 50, 299, 398, 10]
        assert_eq!(
            decode(&encode(&[1, 2, 50, 299, 398, 10]), 10).unwrap(),
            [1, 2, 50, 299, 398, 10]
        );
        assert!(decode("A", 10).is_none()); // impossible length
        assert!(decode("AB!C", 10).is_none()); // not base64url
        assert!(decode("____", 10).is_none()); // a varint that never ends
        assert!(decode(&encode(&[1, 2, 3]), 2).is_none()); // over the limit
    }

    #[test]
    fn parses_strokes_and_skips_bad_ones() {
        let code = format!(
            "v1 1000 600 abcd1234\nk 6 p {}\nb 3 - {}\n+ {}\nr 3 - !!!!\nz 3 - AAAA\ng 3 - AAAA",
            encode(&[10, 20, 50, 5, 5, 10]),
            &encode(&[1, 1, 2, 2])[..4],
            &encode(&[1, 1, 2, 2])[4..],
        );
        let d = parse(&code).unwrap();
        assert_eq!((d.w, d.h, d.id.as_str()), (1000, 600, "abcd1234"));
        assert_eq!(
            d.strokes.len(),
            2,
            "bad colour, bad data and odd counts are left out"
        );
        assert_eq!(
            d.strokes[0].points,
            vec![(10, 20, Some(50)), (15, 25, Some(60))]
        );
        assert_eq!(d.strokes[1].points, vec![(1, 1, None), (3, 3, None)]);
        for bad in [
            "v2 1000 600 abcd1234",
            "v1 50 600 abcd1234",
            "v1 1000 600 ABCD1234",
            "v1 1000 600",
            "",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn exports_svg_and_a_link() {
        let code = format!(
            "v1 1000 600 abcd1234\nk 6 p {}",
            encode(&[10, 20, 50, 5, 5, 10])
        );
        let md = format!(
            "# Title\n\n```drawing\n{code}\n```\n\n```\n```drawing\nnot a drawing\n```\n\nafter\n"
        );
        let (body, files) = export(&md);
        assert!(body.contains("![Drawing](drawing:abcd1234)"));
        assert!(body.contains("after\n"));
        assert_eq!(
            files.len(),
            1,
            "a fence inside another code block is not a drawing"
        );
        let svg = &files[0].1;
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("viewBox=\"0 0 1000 600\""));
        assert!(svg.contains("fill=\"#1f2328\""));
        assert!(svg.contains(&code), "the strokes are kept in the metadata");
        assert!(!svg.contains("<script"));
        // nothing to do without drawings
        assert_eq!(export("plain\n").0, "plain\n");
    }

    #[test]
    fn search_skips_strokes() {
        let md = "hello\n```drawing\nv1 1000 600 abcd1234\nk 6 - QUJD\n```\nworld";
        assert_eq!(searchable(md), "hello\nworld");
        assert!(matches!(searchable("no drawings"), Cow::Borrowed(_)));
    }

    #[test]
    fn paths() {
        let s = Stroke {
            color: 'k',
            width: 6.0,
            points: vec![(0, 0, None), (10, 0, None), (20, 10, None)],
        };
        assert_eq!(path(&s), "M0 0Q10 0 15 5L20 10");
        let dot = Stroke {
            color: 'k',
            width: 4.0,
            points: vec![(5, 5, Some(50))],
        };
        assert!(path(&dot).starts_with("M3 5a2 2"));
    }
}
