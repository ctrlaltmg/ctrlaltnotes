// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
//! Three-way merge of note text, line by line.
//!
//! Given the text both devices last agreed on (`base`) and each device's edit, the result keeps
//! every change made on either side. It refuses (returns `None`) whenever the two edits touch the
//! same lines, or lines next to each other, or the text is too large or too different to diff
//! cheaply. A refusal is not an error: sync then keeps both versions (the newer as the note, the
//! other as a conflict copy), exactly as before. So a merge is never guessed and no conflict
//! markers are ever written into a note.

/// Diffs that need more edit steps than this are not merged (the work is O(steps^2)).
const MAX_STEPS: usize = 1000;
/// Notes with more lines than this are not merged.
const MAX_LINES: usize = 20_000;

/// One changed region: base lines `b0..b1` became side lines `s0..s1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hunk {
    b0: usize,
    b1: usize,
    s0: usize,
    s1: usize,
}

fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// Matching line pairs (base index, side index) of a shortest edit script (Myers).
fn matches(a: &[&str], b: &[&str]) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as i64, b.len() as i64);
    let lim = ((n + m) as usize).min(MAX_STEPS) as i64;
    let off = lim + 1;
    let mut v = vec![0i64; (2 * lim + 3) as usize];
    let mut trace: Vec<Vec<i64>> = Vec::new();
    for d in 0..=lim {
        trace.push(v.clone());
        let mut k = -d;
        while k <= d {
            let i = (k + off) as usize;
            let mut x = if k == -d || (k != d && v[i - 1] < v[i + 1]) {
                v[i + 1]
            } else {
                v[i - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= n && y >= m {
                return Some(backtrack(&trace, d, n, m, off));
            }
            k += 2;
        }
    }
    None
}

fn backtrack(trace: &[Vec<i64>], d_end: i64, n: i64, m: i64, off: i64) -> Vec<(usize, usize)> {
    let (mut x, mut y) = (n, m);
    let mut out = Vec::new();
    for d in (1..=d_end).rev() {
        let v = &trace[d as usize];
        let k = x - y;
        let i = (k + off) as usize;
        let pk = if k == -d || (k != d && v[i - 1] < v[i + 1]) {
            k + 1
        } else {
            k - 1
        };
        let px = v[(pk + off) as usize];
        let py = px - pk;
        while x > px && y > py {
            x -= 1;
            y -= 1;
            out.push((x as usize, y as usize));
        }
        x = px;
        y = py;
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        out.push((x as usize, y as usize));
    }
    out.reverse();
    out
}

/// The changed regions between `base` and `side`.
fn hunks(base: &[&str], side: &[&str]) -> Option<Vec<Hunk>> {
    let mut out = Vec::new();
    let (mut bi, mut si) = (0, 0);
    let mut ms = matches(base, side)?;
    ms.push((base.len(), side.len())); // sentinel: the end
    for (bm, sm) in ms {
        if bm > bi || sm > si {
            out.push(Hunk {
                b0: bi,
                b1: bm,
                s0: si,
                s1: sm,
            });
        }
        bi = bm + 1;
        si = sm + 1;
    }
    Some(out)
}

/// What `side` holds for base lines `from..to`, given its hunks inside that range.
fn side_text(base: &[&str], side: &[&str], hs: &[Hunk], from: usize, to: usize) -> String {
    let mut s = String::new();
    let mut at = from;
    for h in hs {
        s.extend(base[at..h.b0].iter().copied());
        s.extend(side[h.s0..h.s1].iter().copied());
        at = h.b1;
    }
    s.extend(base[at..to].iter().copied());
    s
}

/// Merge two edits of `base`. `None` = they overlap (or are too large to diff): keep both.
pub fn merge3(base: &str, a: &str, b: &str) -> Option<String> {
    if a == b || b == base {
        return Some(a.to_string());
    }
    if a == base {
        return Some(b.to_string());
    }
    let (bl, al, rl) = (lines(base), lines(a), lines(b));
    if bl.len().max(al.len()).max(rl.len()) > MAX_LINES {
        return None;
    }
    let ha = hunks(&bl, &al)?;
    let hb = hunks(&bl, &rl)?;
    // every hunk, tagged by side, in base order
    let mut all: Vec<(Hunk, bool)> = ha.iter().map(|h| (*h, true)).collect();
    all.extend(hb.iter().map(|h| (*h, false)));
    all.sort_by_key(|(h, side)| (h.b0, h.b1, !*side));
    let mut out = String::new();
    let mut pos = 0;
    let mut i = 0;
    while i < all.len() {
        let (start, mut end) = (all[i].0.b0, all[i].0.b1);
        let mut j = i + 1;
        // a group: hunks that overlap or touch (adjacent lines count as touching)
        while j < all.len() && all[j].0.b0 <= end {
            end = end.max(all[j].0.b1);
            j += 1;
        }
        let group = &all[i..j];
        let ga: Vec<Hunk> = group.iter().filter(|g| g.1).map(|g| g.0).collect();
        let gb: Vec<Hunk> = group.iter().filter(|g| !g.1).map(|g| g.0).collect();
        out.extend(bl[pos..start].iter().copied());
        let ta = side_text(&bl, &al, &ga, start, end);
        let tb = side_text(&bl, &rl, &gb, start, end);
        if ga.is_empty() {
            out.push_str(&tb);
        } else if gb.is_empty() || ta == tb {
            out.push_str(&ta);
        } else {
            return None; // both changed the same place differently
        }
        pos = end;
        i = j;
    }
    out.extend(bl[pos..].iter().copied());
    Some(out)
}

/// Three-way choice for a single value (a title): the side that changed it, or `None` when both
/// changed it differently.
pub fn merge_value<'a>(base: &'a str, a: &'a str, b: &'a str) -> Option<&'a str> {
    if a == b || b == base {
        Some(a)
    } else if a == base {
        Some(b)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_in_different_places_are_both_kept() {
        let base = "one\ntwo\nthree\nfour\nfive\n";
        let a = "ONE\ntwo\nthree\nfour\nfive\n";
        let b = "one\ntwo\nthree\nfour\nFIVE\n";
        assert_eq!(merge3(base, a, b).unwrap(), "ONE\ntwo\nthree\nfour\nFIVE\n");
        assert_eq!(merge3(base, b, a).unwrap(), "ONE\ntwo\nthree\nfour\nFIVE\n");
    }

    #[test]
    fn insertions_and_deletions_combine() {
        let base = "a\nb\nc\nd\ne\nf\n";
        let a = "a\nnew after a\nb\nc\nd\ne\nf\n";
        let b = "a\nb\nc\nd\nf\n"; // e removed
        assert_eq!(merge3(base, a, b).unwrap(), "a\nnew after a\nb\nc\nd\nf\n");
    }

    #[test]
    fn same_line_or_neighbouring_lines_refuse() {
        let base = "a\nb\nc\n";
        assert_eq!(merge3(base, "a\nB1\nc\n", "a\nB2\nc\n"), None);
        assert_eq!(merge3(base, "A\nb\nc\n", "a\nB\nc\n"), None); // adjacent: refused
                                                                  // two insertions at the same place
        assert_eq!(merge3(base, "a\nx\nb\nc\n", "a\ny\nb\nc\n"), None);
    }

    #[test]
    fn identical_edits_and_one_sided_edits() {
        let base = "a\nb\nc\n";
        assert_eq!(merge3(base, "a\nX\nc\n", "a\nX\nc\n").unwrap(), "a\nX\nc\n");
        assert_eq!(merge3(base, base, "z\n").unwrap(), "z\n");
        assert_eq!(merge3(base, "z\n", base).unwrap(), "z\n");
        assert_eq!(merge3("", "a\n", "a\n").unwrap(), "a\n");
        assert_eq!(merge3("", "a\n", "b\n"), None);
    }

    #[test]
    fn last_line_without_newline() {
        let base = "a\nb\nc\nd\ne";
        let a = "A\nb\nc\nd\ne";
        let b = "a\nb\nc\nd\ne and more";
        assert_eq!(merge3(base, a, b).unwrap(), "A\nb\nc\nd\ne and more");
    }

    #[test]
    fn unicode_and_crlf_lines() {
        let base = "çà\r\nmiddle\r\nend ✓\r\n";
        let a = "çà é\r\nmiddle\r\nend ✓\r\n";
        let b = "çà\r\nmiddle\r\nend ✓\r\nadded 🙂\r\n";
        assert_eq!(
            merge3(base, a, b).unwrap(),
            "çà é\r\nmiddle\r\nend ✓\r\nadded 🙂\r\n"
        );
    }

    #[test]
    fn huge_rewrites_refuse_instead_of_working_hard() {
        let base: String = (0..3000).map(|i| format!("line {i}\n")).collect();
        let a: String = (0..3000).map(|i| format!("a {i}\n")).collect();
        let b: String = (0..3000).map(|i| format!("b {i}\n")).collect();
        assert_eq!(merge3(&base, &a, &b), None);
    }

    #[test]
    fn values() {
        assert_eq!(merge_value("t", "t", "u"), Some("u"));
        assert_eq!(merge_value("t", "v", "t"), Some("v"));
        assert_eq!(merge_value("t", "v", "v"), Some("v"));
        assert_eq!(merge_value("t", "v", "u"), None);
    }
}
