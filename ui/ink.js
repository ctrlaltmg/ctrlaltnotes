/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* Drawings in notes: the ```drawing block's format, and drawing it as SVG.
 * Same rules as md.js and viz.js: every node is built with createElementNS, there are no HTML
 * strings and no inline styles (colours come from CSS classes in app.css), nothing is loaded
 * from anywhere, and every input is bounded so a hostile note cannot make drawing slow.
 *
 * A drawing is stored in the note itself, so it is encrypted, saved in versions and synced like
 * the rest of the text, and stays exactly as drawn (the strokes, not a picture of them):
 *
 *   ```drawing
 *   v1 1000 600 3fa2c1d0          version, width, height (drawing units), the drawing's id
 *   k 6 p <data>                  a stroke: colour, width, p = with pen pressure (- = without),
 *   + <data>                        its points; "+" lines continue a long stroke
 *   ```
 *
 * Colours: k ink (black, or white in the dark theme), b blue, r red, g green, o orange.
 * <data> is base64url of zigzag varints: the first point, then each point's change from the one
 * before; a point is x, y (whole drawing units) and, with pressure, 0..100.
 * crates/core/src/ink.rs reads the same format (export to SVG, search). */
(function (root) {
  'use strict';
  const SVG = 'http://www.w3.org/2000/svg';
  const COLORS = ['k', 'b', 'r', 'g', 'o'];
  /* the colours an exported SVG or a picture for handwriting recognition uses */
  const HEX = { k: '#1f2328', b: '#2563eb', r: '#dc2626', g: '#16a34a', o: '#ea580c' };
  const LIMIT = { minW: 100, maxW: 4000, minH: 100, maxH: 8000, strokes: 5000, points: 20000, chars: 400000, line: 2000 };
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
  const DEC = new Map([...B64].map((c, i) => [c, i]));

  /* ---------- numbers <-> text ---------- */
  function encode(nums) {
    const bytes = [];
    for (const n of nums) {
      let z = n >= 0 ? n * 2 : -n * 2 - 1;
      while (z >= 128) { bytes.push((z % 128) | 128); z = Math.floor(z / 128); }
      bytes.push(z);
    }
    let out = '';
    for (let i = 0; i < bytes.length; i += 3) {
      const a = bytes[i], b = bytes[i + 1], c = bytes[i + 2];
      out += B64[a >> 2] + B64[((a & 3) << 4) | ((b ?? 0) >> 4)];
      if (b !== undefined) out += B64[((b & 15) << 2) | ((c ?? 0) >> 6)];
      if (c !== undefined) out += B64[c & 63];
    }
    return out;
  }
  /** @returns {number[] | null} */
  function decode(s, max) {
    if (s.length % 4 === 1) return null;
    const bytes = [];
    for (let i = 0; i < s.length; i += 4) {
      const q = [];
      for (let k = i; k < Math.min(i + 4, s.length); k++) { const v = DEC.get(s[k]); if (v === undefined) return null; q.push(v); }
      bytes.push((q[0] << 2) | (q[1] >> 4));
      if (q.length > 2) bytes.push(((q[1] & 15) << 4) | (q[2] >> 2));
      if (q.length > 3) bytes.push(((q[2] & 3) << 6) | q[3]);
    }
    const out = []; let z = 0, mul = 1;
    for (const b of bytes) {
      z += (b & 127) * mul;
      if (b & 128) { mul *= 128; if (mul > 2 ** 28) return null; continue; }
      out.push(z % 2 ? -(z + 1) / 2 : z / 2); z = 0; mul = 1;
      if (out.length > max) return null;
    }
    return mul === 1 ? out : null;
  }

  /* ---------- the block <-> a drawing ---------- */
  /** @typedef {{ c: string, w: number, p: boolean, pts: number[][] }} Stroke  pts: [x, y] or [x, y, pressure] */
  /** @typedef {{ w: number, h: number, id: string, strokes: Stroke[] }} Drawing */
  /** A drawing from the block's text, or null when it is not one. Strokes that cannot be read are
   * left out. @returns {Drawing | null} */
  function parse(code) {
    const lines = String(code).slice(0, LIMIT.chars + 10000).split('\n');
    const m = /^v1 (\d{3,4}) (\d{3,4}) ([0-9a-f]{8})\s*$/.exec(lines[0] || '');
    if (!m) return null;
    const w = +m[1], h = +m[2];
    if (w < LIMIT.minW || w > LIMIT.maxW || h < LIMIT.minH || h > LIMIT.maxH) return null;
    const raw = []; let points = 0;
    for (const l of lines.slice(1)) {
      let s;
      if ((s = /^([kbrgo]) (\d{1,2}(?:\.\d)?) ([p-]) ([A-Za-z0-9_-]*)\s*$/.exec(l))) raw.push({ c: s[1], w: Math.min(40, Math.max(0.5, +s[2])), p: s[3] === 'p', d: s[4] });
      else if ((s = /^\+ ([A-Za-z0-9_-]+)\s*$/.exec(l)) && raw.length) raw[raw.length - 1].d += s[1];
      if (raw.length > LIMIT.strokes) break;
    }
    const strokes = [];
    for (const r of raw) {
      const n = decode(r.d, (LIMIT.points - points) * 3), step = r.p ? 3 : 2;
      if (!n || !n.length || n.length % step) continue;
      const pts = []; let x = 0, y = 0, f = 0;
      for (let i = 0; i < n.length; i += step) {
        x += n[i]; y += n[i + 1]; if (r.p) f += n[i + 2];
        pts.push(r.p ? [x, y, Math.max(0, Math.min(100, f))] : [x, y]);
      }
      points += pts.length;
      strokes.push({ c: r.c, w: r.w, p: r.p, pts });
    }
    return { w, h, id: m[3], strokes };
  }
  /** The block's text (without the fences). */
  function serialize(d) {
    const out = ['v1 ' + d.w + ' ' + d.h + ' ' + d.id];
    for (const s of d.strokes) {
      const nums = []; let x = 0, y = 0, f = 0;
      for (const p of s.pts) {
        const px = Math.round(p[0]), py = Math.round(p[1]);
        nums.push(px - x, py - y); x = px; y = py;
        if (s.p) { const pf = Math.round(p[2] ?? 50); nums.push(pf - f); f = pf; }
      }
      const data = encode(nums);
      out.push(s.c + ' ' + (Math.round(s.w * 10) / 10) + ' ' + (s.p ? 'p' : '-') + ' ' + data.slice(0, LIMIT.line));
      for (let i = LIMIT.line; i < data.length; i += LIMIT.line) out.push('+ ' + data.slice(i, i + LIMIT.line));
    }
    return out.join('\n');
  }
  function newId() { const b = new Uint8Array(4); crypto.getRandomValues(b); return [...b].map((x) => x.toString(16).padStart(2, '0')).join(''); }
  /** A new, empty drawing's whole block (fences included). */
  function block(w, h) { return '```drawing\n' + serialize({ w, h, id: newId(), strokes: [] }) + '\n```'; }

  /* Where the drawing `id` is in a note's Markdown: its fence lines, or null. */
  function locate(lines, id) {
    for (let i = 0; i < lines.length; i++) {
      const f = /^( {0,3})(`{3,}|~{3,})\s*drawing\s*$/.exec(lines[i]);
      if (!f) continue;
      let j = i + 1; const close = new RegExp('^ {0,3}' + (f[2][0] === '`' ? '`' : '~') + '{' + f[2].length + ',}\\s*$');
      while (j < lines.length && !close.test(lines[j])) j++;
      const head = /^v1 \d+ \d+ ([0-9a-f]{8})/.exec(lines[i + 1] || '');
      if (head && head[1] === id) return { i, j, indent: f[1], fence: f[2] };
      i = j;
    }
    return null;
  }
  /** The text of the drawing `id` in a note's Markdown (without the fences), or null. */
  function find(md, id) {
    const lines = String(md).split('\n'); const at = locate(lines, id);
    return at ? lines.slice(at.i + 1, at.j).join('\n') : null;
  }
  /* Put `code` (null: remove the block) in place of the drawing `id` in a note's Markdown.
   * Returns the new Markdown, or null when the drawing is not there. `after` is added as a
   * paragraph below the drawing (recognised handwriting). */
  function replace(md, id, code, after) {
    const lines = String(md).split('\n'); const at = locate(lines, id);
    if (!at) return null;
    let { i, j } = at;
    const keep = code == null ? [] : [lines[i], ...String(code).split('\n'), at.indent + at.fence];
    if (after) keep.push('', ...String(after).split('\n'));
    // removing: drop one blank line it leaves behind
    if (code == null && !after && j + 1 < lines.length && !lines[j + 1].trim() && (i === 0 || !lines[i - 1].trim())) j++;
    lines.splice(i, j - i + 1, ...keep);
    return lines.join('\n');
  }

  /* ---------- outlines ---------- */
  const r1 = (n) => Math.round(n * 10) / 10;
  /* Half the line width at each point: pen pressure makes the line thinner or thicker. */
  function radii(s) {
    if (!s.p) return null;
    const pr = s.pts.map((p) => p[2] ?? 50);
    return pr.map((_, i) => {
      const a = pr[Math.max(0, i - 1)], b = pr[i], c = pr[Math.min(pr.length - 1, i + 1)];
      return (s.w / 2) * (0.3 + 1.4 * ((a + 2 * b + c) / 4) / 100);
    });
  }
  /* One stroke as path data: a smoothed line to draw with `stroke-width` (no pressure), or the
   * outline of a line of varying width to fill (pressure). */
  function path(s) {
    const P = s.pts; const r = radii(s);
    if (!P.length) return '';
    if (!r) {
      if (P.length === 1) return 'M' + r1(P[0][0]) + ' ' + r1(P[0][1]) + 'l0.01 0';
      let d = 'M' + r1(P[0][0]) + ' ' + r1(P[0][1]);
      for (let i = 1; i < P.length - 1; i++) d += 'Q' + r1(P[i][0]) + ' ' + r1(P[i][1]) + ' ' + r1((P[i][0] + P[i + 1][0]) / 2) + ' ' + r1((P[i][1] + P[i + 1][1]) / 2);
      const z = P[P.length - 1];
      return d + 'L' + r1(z[0]) + ' ' + r1(z[1]);
    }
    if (P.length === 1) {
      const [x, y] = P[0], q = r1(Math.max(0.3, r[0]));
      return 'M' + r1(x - q) + ' ' + r1(y) + 'a' + q + ' ' + q + ' 0 1 0 ' + 2 * q + ' 0a' + q + ' ' + q + ' 0 1 0 ' + -2 * q + ' 0Z';
    }
    const L = [], R = [];
    for (let i = 0; i < P.length; i++) {
      const a = P[Math.max(0, i - 1)], b = P[Math.min(P.length - 1, i + 1)];
      let dx = b[0] - a[0], dy = b[1] - a[1]; const len = Math.hypot(dx, dy) || 1; dx /= len; dy /= len;
      L.push([P[i][0] - dy * r[i], P[i][1] + dx * r[i]]); R.push([P[i][0] + dy * r[i], P[i][1] - dx * r[i]]);
    }
    const pt = (p) => r1(p[0]) + ' ' + r1(p[1]);
    const end = r1(Math.max(0.3, r[P.length - 1])), start = r1(Math.max(0.3, r[0]));
    let d = 'M' + pt(L[0]);
    for (let i = 1; i < L.length; i++) d += 'L' + pt(L[i]);
    d += 'A' + end + ' ' + end + ' 0 0 1 ' + pt(R[R.length - 1]);
    for (let i = R.length - 2; i >= 0; i--) d += 'L' + pt(R[i]);
    return d + 'A' + start + ' ' + start + ' 0 0 1 ' + pt(L[0]) + 'Z';
  }

  /* ---------- the drawing as SVG ---------- */
  function s(tag, attrs) { const e = document.createElementNS(SVG, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v)); return e; }
  /** One stroke as an SVG path (colour from the class). */
  function strokeEl(st) {
    return st.p ? s('path', { d: path(st), class: 'ink-' + st.c, fill: 'currentColor' })
      : s('path', { d: path(st), class: 'ink-' + st.c, fill: 'none', stroke: 'currentColor', 'stroke-width': st.w, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' });
  }
  function svg(d) {
    const e = s('svg', { viewBox: '0 0 ' + d.w + ' ' + d.h, class: 'ink-svg', role: 'img', preserveAspectRatio: 'xMidYMid meet' });
    for (const st of d.strokes) e.append(strokeEl(st));
    return e;
  }
  /* The preview of a ```drawing block. `fail` is the message for a block that is not a drawing. */
  function view(code, fail) {
    const d = parse(code);
    if (!d) { const e = document.createElement('div'); e.className = 'viz-err'; e.textContent = fail || 'This drawing could not be read.'; return e; }
    const f = document.createElement('figure'); f.className = 'ink'; f.setAttribute('data-ink', d.id);
    f.append(svg(d));
    return f;
  }

  root.CANInk = { COLORS, HEX, LIMIT, encode, decode, parse, serialize, block, find, replace, path, strokeEl, svg, view, newId };
})(typeof window !== 'undefined' ? window : globalThis);
