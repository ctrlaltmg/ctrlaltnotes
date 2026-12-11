/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* Charts, flowcharts and math for the Markdown preview.
 * Same rules as md.js: every node is built with createElement(NS)/textContent, there are no
 * HTML strings, no inline styles (colours come from CSS classes in app.css) and nothing is
 * loaded from anywhere. Every input is bounded so a hostile note cannot make rendering slow.
 *
 *   ```chart                      ```flow                         $x^2$ inline, or a block:
 *   type: bar|hbar|line|area|     direction: TB|LR                $$
 *         pie|donut               (Start) -> {Ready?}             \frac{a}{b} + \sqrt{x}
 *   title: Sales                  {Ready?} -> [Ship] : yes        $$
 *   series: 2025, 2026            {Ready?} --> [/Fix/] : no
 *   stacked: yes  unit: €         [/Fix/] -> {Ready?}
 *   labels: yes                   [Ship] ==> ((Done))
 *   Jan: 10, 12                   ```
 *   Feb: 14, 18
 *   ```
 */
(function (root) {
  'use strict';
  const SVG = 'http://www.w3.org/2000/svg', MML = 'http://www.w3.org/1998/Math/MathML';
  let uid = 0;
  function s(tag, attrs, text) {
    const e = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs || {})) e.setAttribute(k, String(v));
    if (text != null) e.textContent = text;
    return e;
  }
  const fmt = (n) => (Math.abs(n) >= 1000 || Number.isInteger(n) ? String(Math.round(n * 100) / 100) : String(Math.round(n * 1000) / 1000));
  function compact(n) {           // axis labels: 1200 -> 1.2k
    const a = Math.abs(n);
    for (const [d, u] of /** @type {[number, string][]} */ ([[1e12, 'T'], [1e9, 'B'], [1e6, 'M'], [1e3, 'k']])) if (a >= d) return String(Math.round(n / d * 10) / 10) + u;
    return fmt(n);
  }
  const clip = (t, n) => (t.length > n ? t.slice(0, n - 1) + '…' : t);
  const f2 = (n) => n.toFixed(2);
  function fail(msg) { const e = document.createElement('div'); e.className = 'viz-err'; e.textContent = msg; return e; }
  function figure(svg, title, kind) {
    const f = document.createElement('figure'); f.className = 'viz viz-' + kind; f.append(svg);
    if (title) { const c = document.createElement('figcaption'); c.textContent = title; f.append(c); }
    return f;
  }

  /* ---------------- charts ---------------- */
  const MAX_ROWS = 60, MAX_SERIES = 6, TYPES = ['bar', 'hbar', 'line', 'area', 'pie', 'donut'];
  const yes = (v) => /^(yes|true|on|1)$/i.test(v);
  function parseChart(text) {
    const spec = { type: 'bar', title: '', series: [], rows: [], stacked: false, unit: '', labels: false };
    for (const raw of text.split('\n').slice(0, 200)) {
      const line = raw.trim(); if (!line || line.startsWith('#')) continue;
      const i = line.lastIndexOf(':'); if (i <= 0) throw new Error('each line needs "label: value"');
      const k = line.slice(0, i).trim(), v = line.slice(i + 1).trim(), kl = k.toLowerCase();
      if (kl === 'type') { if (!TYPES.includes(v.toLowerCase())) throw new Error('type must be ' + TYPES.join(', ')); spec.type = v.toLowerCase(); continue; }
      if (kl === 'title') { spec.title = clip(v, 120); continue; }
      if (kl === 'series') { spec.series = v.split(',').map((x) => clip(x.trim(), 40)).slice(0, MAX_SERIES); continue; }
      if (kl === 'stacked') { spec.stacked = yes(v); continue; }
      if (kl === 'labels') { spec.labels = yes(v); continue; }
      if (kl === 'unit') { spec.unit = clip(v, 8); continue; }
      const vals = v.split(',').map((x) => Number(x.trim().replace(/\s/g, '')));
      if (!vals.length || vals.some((x) => !Number.isFinite(x))) throw new Error('"' + clip(k, 30) + '" needs numbers');
      if (spec.rows.length >= MAX_ROWS) throw new Error('at most ' + MAX_ROWS + ' rows');
      spec.rows.push({ label: clip(k, 40), vals: vals.slice(0, MAX_SERIES) });
    }
    if (!spec.rows.length) throw new Error('no data rows');
    spec.n = Math.max(...spec.rows.map((r) => r.vals.length));
    return spec;
  }
  /* A tidy tick step (1, 2, 2.5 or 5 × 10ⁿ) so about 4 steps cover v. */
  function niceStep(v) { const raw = v / 4, p = Math.pow(10, Math.floor(Math.log10(raw))); for (const k of [1, 2, 2.5, 5, 10]) if (k * p >= raw) return k * p; return 10 * p; }
  /* Legend items flow left to right and wrap; returns the height used. */
  function legend(svg, names, x, y, maxW) {
    let cx = x, cy = y;
    names.forEach((n, k) => {
      const label = clip(n, 22), w = 22 + label.length * 6.4;
      if (cx > x && cx + w > x + maxW) { cx = x; cy += 18; }
      svg.append(s('rect', { x: cx, y: cy - 9, width: 10, height: 10, rx: 3, class: 'c' + (k % MAX_SERIES + 1) }));
      svg.append(s('text', { x: cx + 15, y: cy, class: 'viz-l' }, label));
      cx += w;
    });
    return cy - y + 18;
  }
  function legendRows(names, maxW) {
    let cx = 0, rows = 1;
    names.forEach((n) => { const w = 22 + clip(n, 22).length * 6.4; if (cx > 0 && cx + w > maxW) { rows++; cx = 0; } cx += w; });
    return names.length ? rows : 0;
  }
  /* Smooth line through points without overshooting the data (monotone cubic). */
  function smooth(pts) {
    const n = pts.length;
    if (n < 3) return 'M' + pts.map((p) => f2(p[0]) + ' ' + f2(p[1])).join(' L');
    const dx = [], m = [], t = new Array(n).fill(0);
    for (let i = 0; i < n - 1; i++) { dx[i] = pts[i + 1][0] - pts[i][0] || 1e-9; m[i] = (pts[i + 1][1] - pts[i][1]) / dx[i]; }
    t[0] = m[0]; t[n - 1] = m[n - 2];
    for (let i = 1; i < n - 1; i++) t[i] = m[i - 1] * m[i] <= 0 ? 0 : (m[i - 1] + m[i]) / 2;
    for (let i = 0; i < n - 1; i++) {
      if (m[i] === 0) { t[i] = 0; t[i + 1] = 0; continue; }
      const a = t[i] / m[i], b = t[i + 1] / m[i], q = a * a + b * b;
      if (q > 9) { const k = 3 / Math.sqrt(q); t[i] = k * a * m[i]; t[i + 1] = k * b * m[i]; }
    }
    let d = 'M' + f2(pts[0][0]) + ' ' + f2(pts[0][1]);
    for (let i = 0; i < n - 1; i++) {
      const h = dx[i] / 3;
      d += ' C' + f2(pts[i][0] + h) + ' ' + f2(pts[i][1] + t[i] * h) + ' ' + f2(pts[i + 1][0] - h) + ' ' + f2(pts[i + 1][1] - t[i + 1] * h) + ' ' + f2(pts[i + 1][0]) + ' ' + f2(pts[i + 1][1]);
    }
    return d;
  }
  function chart(text) {
    let spec; try { spec = parseChart(text); } catch (e) { return fail('Chart: ' + e.message); }
    const id = ++uid, u = spec.unit, val = (v) => fmt(v) + (u ? ' ' + u : ''), axis = (v) => (v === 0 ? '0' : compact(v) + (u && u.length <= 2 ? u : ''));
    const names = spec.series.length ? spec.series : (spec.n > 1 ? Array.from({ length: spec.n }, (_, k) => 'Series ' + (k + 1)) : []);
    const desc = spec.rows.map((r) => r.label + ': ' + r.vals.map(val).join(', ')).join('; ');
    const open = (W, H) => {
      const svg = s('svg', { viewBox: '0 0 ' + W + ' ' + H, role: 'img', 'aria-labelledby': 'vt' + id, class: 'viz-svg' });
      svg.append(s('title', { id: 'vt' + id }, spec.title || (spec.type + ' chart')));
      svg.append(s('desc', {}, desc));
      return svg;
    };

    if (spec.type === 'pie' || spec.type === 'donut') {
      const vals = spec.rows.map((r) => Math.max(0, r.vals[0])), total = vals.reduce((a, b) => a + b, 0);
      if (total <= 0) return fail('Chart: a ' + spec.type + ' needs positive values');
      const shown = Math.min(spec.rows.length, 14), W = 560, H = Math.max(300, 48 + shown * 20), svg = open(W, H);
      const cx = 150, cy = H / 2, R = 124, r0 = spec.type === 'donut' ? R * 0.58 : 0;
      const pt = (a, r) => f2(cx + r * Math.cos(a)) + ' ' + f2(cy + r * Math.sin(a));
      let a0 = -Math.PI / 2;
      spec.rows.forEach((row, k) => {
        const frac = vals[k] / total; if (frac <= 0) return;
        const cls = 'c' + (k % MAX_SERIES + 1), a1 = a0 + frac * 2 * Math.PI, large = frac > 0.5 ? 1 : 0;
        let d;
        if (frac >= 0.9999) {                       // one slice: a full circle (or ring)
          d = 'M' + pt(-Math.PI / 2, R) + ' A' + R + ' ' + R + ' 0 1 1 ' + pt(Math.PI / 2, R) + ' A' + R + ' ' + R + ' 0 1 1 ' + pt(-Math.PI / 2, R) + ' Z';
          if (r0) d += ' M' + pt(-Math.PI / 2, r0) + ' A' + r0 + ' ' + r0 + ' 0 1 0 ' + pt(Math.PI / 2, r0) + ' A' + r0 + ' ' + r0 + ' 0 1 0 ' + pt(-Math.PI / 2, r0) + ' Z';
        } else if (r0) d = 'M' + pt(a0, R) + ' A' + R + ' ' + R + ' 0 ' + large + ' 1 ' + pt(a1, R) + ' L' + pt(a1, r0) + ' A' + r0 + ' ' + r0 + ' 0 ' + large + ' 0 ' + pt(a0, r0) + ' Z';
        else d = 'M' + cx + ' ' + cy + ' L' + pt(a0, R) + ' A' + R + ' ' + R + ' 0 ' + large + ' 1 ' + pt(a1, R) + ' Z';
        const slice = s('path', { d, class: cls + ' viz-slice', 'fill-rule': 'evenodd' });
        slice.append(s('title', {}, row.label + ': ' + val(vals[k]) + ' (' + Math.round(frac * 100) + '%)'));
        svg.append(slice);
        if (frac >= 0.07) {                          // the share on the slice itself when it fits
          const mid = (a0 + a1) / 2, rr = r0 ? (R + r0) / 2 : R * 0.64;
          svg.append(s('text', { x: f2(cx + rr * Math.cos(mid)), y: f2(cy + rr * Math.sin(mid) + 4), class: 'viz-pl viz-c' }, Math.round(frac * 100) + '%'));
        }
        a0 = a1;
      });
      if (r0) {
        svg.append(s('text', { x: cx, y: cy - 2, class: 'viz-big viz-c' }, compact(total) + (u && u.length <= 2 ? u : '')));
        svg.append(s('text', { x: cx, y: cy + 16, class: 'viz-l viz-c' }, u && u.length > 2 ? 'total ' + u : 'total'));
      }
      const ly = cy - (shown - 1) * 10;
      spec.rows.slice(0, shown).forEach((row, k) => {
        const y = ly + k * 20;
        svg.append(s('rect', { x: 306, y: y - 9, width: 11, height: 11, rx: 3, class: 'c' + (k % MAX_SERIES + 1) }));
        svg.append(s('text', { x: 324, y, class: 'viz-l' }, clip(row.label, 22) + ' · ' + Math.round(vals[k] / total * 100) + '%'));
      });
      return figure(svg, spec.title, 'chart');
    }

    const horiz = spec.type === 'hbar', stack = spec.stacked && spec.type !== 'line' && spec.n > 1;
    // value range, with stacking summing positives up and negatives down
    let hiV = 0, loV = 0;
    spec.rows.forEach((r) => {
      if (stack) { let p = 0, q = 0; r.vals.forEach((v) => { if (v >= 0) p += v; else q += v; }); hiV = Math.max(hiV, p); loV = Math.min(loV, q); }
      else r.vals.forEach((v) => { hiV = Math.max(hiV, v); loV = Math.min(loV, v); });
    });
    const tick = niceStep(hiV - loV > 0 ? hiV - loV : 1), hi = hiV > 0 ? Math.ceil(hiV / tick - 1e-9) * tick : (loV < 0 ? 0 : 1), lo = loV < 0 ? Math.floor(loV / tick + 1e-9) * tick : 0;
    const nTicks = Math.max(1, Math.min(12, Math.round((hi - lo) / tick)));
    const W = 560, lgW = W - 70, lgRows = legendRows(names, lgW);
    const labelW = horiz ? Math.min(120, 12 + Math.max(...spec.rows.map((r) => clip(r.label, 16).length)) * 6.4) : 0;
    const rowsH = horiz ? Math.max(200, spec.rows.length * Math.max(18, 12 + 8 * (stack ? 1 : spec.n))) : 236;
    const T = 18, L = horiz ? labelW + 8 : 52, PW = W - L - 18, PH = rowsH, H = T + PH + 30 + lgRows * 18 + (lgRows ? 8 : 0);
    const svg = open(W, H);
    // value axis: Y (vertical charts) or X (horizontal bars)
    const pos = (v) => (horiz ? L + (v - lo) / (hi - lo) * PW : T + PH - (v - lo) / (hi - lo) * PH);
    for (let k = 0; k <= nTicks; k++) {
      const v = lo + (hi - lo) * k / nTicks, p = pos(v);
      if (horiz) {
        svg.append(s('line', { x1: f2(p), x2: f2(p), y1: T, y2: T + PH, class: 'viz-grid' }));
        svg.append(s('text', { x: f2(p), y: T + PH + 16, class: 'viz-l viz-c' }, axis(v)));
      } else {
        svg.append(s('line', { x1: L, x2: L + PW, y1: f2(p), y2: f2(p), class: 'viz-grid' }));
        svg.append(s('text', { x: L - 8, y: f2(p + 4), class: 'viz-l viz-r' }, axis(v)));
      }
    }
    const step = (horiz ? PH : PW) / spec.rows.length;
    spec.rows.forEach((r, i) => {                 // category labels
      const c = (horiz ? T : L) + step * i + step / 2;
      if (horiz) svg.append(s('text', { x: L - 8, y: f2(c + 4), class: 'viz-l viz-r' }, clip(r.label, 16)));
      else if (spec.rows.length <= 16 || i % Math.ceil(spec.rows.length / 16) === 0) svg.append(s('text', { x: f2(c), y: T + PH + 16, class: 'viz-l viz-c' }, clip(r.label, 10)));
    });
    const valueLabel = (x, y, v, anchor) => { if (spec.labels) svg.append(s('text', { x: f2(x), y: f2(y), class: 'viz-l viz-v ' + anchor }, compact(v))); };
    if (spec.type === 'bar' || horiz) {
      const groupW = step * 0.72, bw = stack ? groupW : Math.max(2, groupW / spec.n);
      spec.rows.forEach((r, i) => {
        let up = 0, down = 0;
        r.vals.forEach((v, k) => {
          let a, b;
          if (stack) { if (v >= 0) { a = up; b = up + v; up = b; } else { a = down; b = down + v; down = b; } }
          else { a = 0; b = v; }
          const p0 = pos(a), p1 = pos(b), off = (horiz ? T : L) + step * i + (step - groupW) / 2 + (stack ? 0 : k * bw);
          const len = Math.max(0.5, Math.abs(p1 - p0)), thick = Math.max(1, bw - (stack ? 0 : 1.5));
          const rect = horiz ? s('rect', { x: f2(Math.min(p0, p1)), y: f2(off), width: f2(len), height: f2(thick), rx: Math.min(3, thick / 3), class: 'c' + (k + 1) + ' viz-bar' })
            : s('rect', { x: f2(off), y: f2(Math.min(p0, p1)), width: f2(thick), height: f2(len), rx: Math.min(3, thick / 3), class: 'c' + (k + 1) + ' viz-bar' });
          rect.append(s('title', {}, r.label + (names[k] ? ' · ' + names[k] : '') + ': ' + val(v))); svg.append(rect);
          if (!stack) horiz ? valueLabel(p1 + (v < 0 ? -4 : 4), off + thick / 2 + 4, v, v < 0 ? 'viz-r' : '') : valueLabel(off + thick / 2, p1 + (v < 0 ? 12 : -4), v, 'viz-c');
        });
        if (stack) { const tot = up + down; horiz ? valueLabel(pos(up) + 4, (T + step * i + step / 2) + 4, tot, '') : valueLabel(L + step * i + step / 2, pos(up) - 4, tot, 'viz-c'); }
      });
    } else {                                       // line / area
      const base = new Array(spec.rows.length).fill(0);
      for (let k = 0; k < spec.n; k++) {
        const pts = [], lowPts = [];
        spec.rows.forEach((r, i) => {
          if (r.vals[k] === undefined) return;
          const x = L + step * i + step / 2, v0 = stack ? base[i] : 0, v1 = v0 + r.vals[k];
          if (stack) base[i] = v1;
          pts.push([x, pos(v1), r.vals[k], r.label]); lowPts.push([x, pos(v0)]);
        });
        if (!pts.length) continue;
        if (spec.type === 'area') {
          const back = lowPts.slice().reverse();
          const d = smooth(pts) + ' L' + f2(back[0][0]) + ' ' + f2(back[0][1]) + (stack ? ' ' + smooth(back).replace(/^M/, 'L') : ' L' + f2(back[back.length - 1][0]) + ' ' + f2(back[back.length - 1][1])) + ' Z';
          svg.append(s('path', { d, class: 'viz-area a' + (k + 1) }));
        }
        svg.append(s('path', { d: smooth(pts), class: 'viz-line s' + (k + 1) }));
        pts.forEach((p) => {
          const dot = s('circle', { cx: f2(p[0]), cy: f2(p[1]), r: pts.length > 24 ? 2 : 3.2, class: 'c' + (k + 1) + ' viz-dot' });
          dot.append(s('title', {}, p[3] + (names[k] ? ' · ' + names[k] : '') + ': ' + val(p[2]))); svg.append(dot);
          valueLabel(p[0], p[1] - 8, p[2], 'viz-c');
        });
      }
    }
    if (horiz) svg.append(s('line', { x1: f2(pos(0)), x2: f2(pos(0)), y1: T, y2: T + PH, class: 'viz-axis' }));
    else svg.append(s('line', { x1: L, x2: L + PW, y1: f2(pos(0)), y2: f2(pos(0)), class: 'viz-axis' }));
    if (names.length) legend(svg, names, L, T + PH + 40, lgW);
    return figure(svg, spec.title, 'chart');
  }

  /* ---------------- flowcharts ---------------- */
  const MAX_NODES = 60, MAX_EDGES = 120;
  // (text) rounded · {text} decision · ((text)) circle · [/text/] input/output · [text] or text: box
  function shapeOf(raw) {
    const t = raw.trim();
    let m;
    if ((m = /^\(\((.+)\)\)$/.exec(t))) return ['circle', m[1]];
    if ((m = /^\[\/(.+)\/\]$/.exec(t))) return ['io', m[1]];
    if ((m = /^\((.+)\)$/.exec(t))) return ['round', m[1]];
    if ((m = /^\{(.+)\}$/.exec(t))) return ['decision', m[1]];
    if ((m = /^\[(.+)\]$/.exec(t))) return ['box', m[1]];
    return [null, t];
  }
  /* "A -> B ==> C" into ['A', '', 'B', 'thick', 'C']: box, arrow style, box, … */
  const ARROWS = [['==>', 'thick'], ['-' + '->', 'dash'], ['->', '']];
  function splitArrows(line) {
    const out = []; let start = 0, i = 0;
    while (i < line.length) {
      const a = ARROWS.find(([tok]) => line.startsWith(tok, i));
      if (a) { out.push(line.slice(start, i).trim(), a[1]); i += a[0].length; start = i; } else i++;
    }
    out.push(line.slice(start).trim());
    return out;
  }
  function parseFlow(text) {
    const nodes = new Map(), edges = [];
    let dir = 'TB';
    const node = (raw) => {
      const [shape, inner] = shapeOf(raw), name = clip(inner.trim(), 60); if (!name) throw new Error('empty box name');
      if (!nodes.has(name)) { if (nodes.size >= MAX_NODES) throw new Error('at most ' + MAX_NODES + ' boxes'); nodes.set(name, { name, i: nodes.size, shape: shape || 'box' }); }
      const n = nodes.get(name); if (shape && !n.shaped) { n.shape = shape; n.shaped = true; }
      return n;
    };
    for (const raw of text.split('\n').slice(0, 300)) {
      const line = raw.trim(); if (!line || line.startsWith('#')) continue;
      const d = /^direction\s*:\s*(TB|TD|LR|BT|RL)$/i.exec(line);
      if (d) { dir = /^(LR|RL)$/i.test(d[1]) ? 'LR' : 'TB'; continue; }
      const parts = splitArrows(line);                     // box, arrow style, box, arrow style, …
      if (parts.length === 1) { node(line); continue; }
      let label = '';
      const last = parts[parts.length - 1], c = last.lastIndexOf(':');
      if (c >= 0) { label = clip(last.slice(c + 1).trim(), 30); parts[parts.length - 1] = last.slice(0, c); }
      for (let k = 0; k + 2 < parts.length; k += 2) {
        if (edges.length >= MAX_EDGES) throw new Error('at most ' + MAX_EDGES + ' arrows');
        const style = parts[k + 1];
        edges.push({ a: node(parts[k]), b: node(parts[k + 2]), label: k + 3 === parts.length ? label : '', style });
      }
    }
    if (!nodes.size) throw new Error('no boxes');
    return { nodes: [...nodes.values()], edges, dir };
  }
  function wrapText(t, max) {                     // up to 3 lines of about `max` characters
    const words = t.split(/\s+/), lines = [];
    let cur = '';
    for (const w of words) {
      if (!cur) cur = w; else if ((cur + ' ' + w).length <= max) cur += ' ' + w; else { lines.push(cur); cur = w; }
    }
    if (cur) lines.push(cur);
    const out = lines.slice(0, 3).map((l) => clip(l, max + 2));
    if (lines.length > 3) out[2] = clip(out[2] + '…', max + 2);
    return out;
  }
  function flow(text) {
    let g; try { g = parseFlow(text); } catch (e) { return fail('Flowchart: ' + e.message); }
    const LR = g.dir === 'LR';
    const out = new Map(g.nodes.map((n) => [n, []]));
    g.edges.forEach((e) => out.get(e.a).push(e));
    // back edges (they close a loop) are found with a depth-first search and drawn apart
    const state = new Map(), back = new Set();
    const dfs = (n) => { state.set(n, 1); for (const e of out.get(n)) { const st = state.get(e.b); if (st === 1) back.add(e); else if (!st) dfs(e.b); } state.set(n, 2); };
    g.nodes.forEach((n) => { if (!state.get(n)) dfs(n); });
    const level = new Map(g.nodes.map((n) => [n, 0]));
    for (let pass = 0; pass < g.nodes.length; pass++) {
      let changed = false;
      for (const e of g.edges) if (!back.has(e) && e.a !== e.b && level.get(e.b) < level.get(e.a) + 1) { level.set(e.b, level.get(e.a) + 1); changed = true; }
      if (!changed) break;
    }
    // node sizes from their (wrapped) text and shape
    const charW = 7.1, LH = 15;
    g.nodes.forEach((n) => {
      n.lines = wrapText(n.name, 22);
      const tw = Math.max(...n.lines.map((l) => l.length)) * charW, th = n.lines.length * LH;
      if (n.shape === 'decision') { n.w = Math.max(96, tw * 1.45 + 30); n.h = Math.max(54, th * 1.6 + 22); }
      else if (n.shape === 'circle') { n.w = n.h = Math.max(56, Math.max(tw, th) + 26); }
      else { n.w = Math.max(76, tw + 28) + (n.shape === 'io' ? 20 : 0); n.h = Math.max(36, th + 18); }
    });
    const ranks = []; g.nodes.forEach((n) => { (ranks[level.get(n)] = ranks[level.get(n)] || []).push(n); });
    const GAP = 30, RGAP = LR ? 74 : 58, M = 18;
    // across = the axis along which nodes of one rank sit side by side
    const across = (n) => (LR ? n.h : n.w), along = (n) => (LR ? n.w : n.h);
    const rankSize = ranks.map((r) => Math.max(...r.map(along)));
    const rankSpan = ranks.map((r) => r.reduce((a, n) => a + across(n), 0) + GAP * (r.length - 1));
    const spanMax = Math.max(...rankSpan);
    let offset = M;
    ranks.forEach((r, k) => {
      let c = M + 40 + (spanMax - rankSpan[k]) / 2;
      r.forEach((n) => {
        const a = offset + (rankSize[k] - along(n)) / 2;
        if (LR) { n.x = a; n.y = c; } else { n.x = c; n.y = a; }
        c += across(n) + GAP;
      });
      offset += rankSize[k] + RGAP;
    });
    const total = offset - RGAP + M, W = LR ? total + 8 : spanMax + 80 + M * 2, H = LR ? spanMax + 80 + M * 2 : total + 8;
    const id = ++uid;
    // natural size (never stretched wider than drawn), shrinking to fit a narrow window
    const svg = s('svg', { viewBox: '0 0 ' + W.toFixed(0) + ' ' + H.toFixed(0), width: W.toFixed(0), height: H.toFixed(0), role: 'img', 'aria-labelledby': 'vt' + id, class: 'viz-svg' });
    svg.append(s('title', { id: 'vt' + id }, 'Flowchart'));
    svg.append(s('desc', {}, g.edges.map((e) => e.a.name + ' to ' + e.b.name + (e.label ? ' (' + e.label + ')' : '')).join('; ')));
    const defs = s('defs'), mk = s('marker', { id: 'va' + id, viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 10, markerHeight: 10, markerUnits: 'userSpaceOnUse', orient: 'auto-start-reverse' });
    mk.append(s('path', { d: 'M0 0 L10 5 L0 10 z', class: 'viz-arrow' })); defs.append(mk); svg.append(defs);
    const cx = (n) => n.x + n.w / 2, cy = (n) => n.y + n.h / 2;
    /** @type {[string, number, number][]} */
    const labels = [];
    for (const e of g.edges) {
      const a = e.a, b = e.b;
      let d, lx, ly;
      const backward = back.has(e) || a === b || level.get(b) <= level.get(a);
      if (backward && !LR) {                        // loop back up along the right side
        const x1 = a.x + a.w, y1 = cy(a), x2 = b.x + b.w, y2 = cy(b), bend = Math.max(x1, x2) + 36;
        d = 'M' + f2(x1) + ' ' + f2(y1) + ' C' + f2(bend) + ' ' + f2(y1) + ' ' + f2(bend) + ' ' + f2(y2) + ' ' + f2(x2 + 2) + ' ' + f2(y2); lx = bend - 4; ly = (y1 + y2) / 2;
      } else if (backward) {                        // LR: loop back underneath
        const x1 = cx(a), y1 = a.y + a.h, x2 = cx(b), y2 = b.y + b.h, bend = Math.max(y1, y2) + 34;
        d = 'M' + f2(x1) + ' ' + f2(y1) + ' C' + f2(x1) + ' ' + f2(bend) + ' ' + f2(x2) + ' ' + f2(bend) + ' ' + f2(x2) + ' ' + f2(y2 + 2); lx = (x1 + x2) / 2; ly = bend - 4;
      } else if (LR) {
        const x1 = a.x + a.w, y1 = cy(a), x2 = b.x - 2, y2 = cy(b);
        d = 'M' + f2(x1) + ' ' + f2(y1) + ' C' + f2(x1 + 34) + ' ' + f2(y1) + ' ' + f2(x2 - 34) + ' ' + f2(y2) + ' ' + f2(x2) + ' ' + f2(y2); lx = (x1 + x2) / 2; ly = (y1 + y2) / 2;
      } else {
        const x1 = cx(a), y1 = a.y + a.h, x2 = cx(b), y2 = b.y - 2;
        d = 'M' + f2(x1) + ' ' + f2(y1) + ' C' + f2(x1) + ' ' + f2(y1 + 30) + ' ' + f2(x2) + ' ' + f2(y2 - 30) + ' ' + f2(x2) + ' ' + f2(y2); lx = (x1 + x2) / 2; ly = (y1 + y2) / 2;
      }
      svg.append(s('path', { d, class: 'viz-edge' + (e.style ? ' viz-' + e.style : ''), 'marker-end': 'url(#va' + id + ')' }));
      if (e.label) labels.push([e.label, lx, ly]);
    }
    for (const n of g.nodes) {
      const { x, y, w, h } = n;
      let shape;
      if (n.shape === 'decision') shape = s('polygon', { points: [[x + w / 2, y], [x + w, y + h / 2], [x + w / 2, y + h], [x, y + h / 2]].map((p) => f2(p[0]) + ',' + f2(p[1])).join(' '), class: 'viz-box viz-decision' });
      else if (n.shape === 'circle') shape = s('circle', { cx: f2(x + w / 2), cy: f2(y + h / 2), r: f2(w / 2), class: 'viz-box viz-circle' });
      else if (n.shape === 'io') shape = s('polygon', { points: [[x + 12, y], [x + w, y], [x + w - 12, y + h], [x, y + h]].map((p) => f2(p[0]) + ',' + f2(p[1])).join(' '), class: 'viz-box viz-io' });
      else shape = s('rect', { x: f2(x), y: f2(y), width: f2(w), height: f2(h), rx: n.shape === 'round' ? h / 2 : 8, class: 'viz-box' + (n.shape === 'round' ? ' viz-round' : '') });
      shape.append(s('title', {}, n.name));
      svg.append(shape);
      const t = s('text', { x: f2(x + w / 2), y: f2(y + h / 2 - (n.lines.length - 1) * LH / 2 + 4), class: 'viz-t viz-c' });
      n.lines.forEach((l, k) => t.append(s('tspan', { x: f2(x + w / 2), dy: k ? LH : 0 }, l)));
      svg.append(t);
    }
    for (const [label, lx, ly] of labels) {      // labels last, on a small pill, so lines never cross them
      const w = label.length * 6.3 + 12;
      svg.append(s('rect', { x: f2(lx - w / 2), y: f2(ly - 9), width: f2(w), height: 17, rx: 8.5, class: 'viz-lbg' }));
      svg.append(s('text', { x: f2(lx), y: f2(ly + 3.5), class: 'viz-l viz-c viz-elabel' }, label));
    }
    return figure(svg, '', 'flow');
  }

  /* ---------------- math (a TeX subset as MathML) ---------------- */
  const GREEK = { alpha: 'α', beta: 'β', gamma: 'γ', delta: 'δ', epsilon: 'ϵ', varepsilon: 'ε', zeta: 'ζ', eta: 'η', theta: 'θ', vartheta: 'ϑ', iota: 'ι', kappa: 'κ', lambda: 'λ', mu: 'μ', nu: 'ν', xi: 'ξ', omicron: 'ο', pi: 'π', varpi: 'ϖ', rho: 'ρ', varrho: 'ϱ', sigma: 'σ', varsigma: 'ς', tau: 'τ', upsilon: 'υ', phi: 'ϕ', varphi: 'φ', chi: 'χ', psi: 'ψ', omega: 'ω',
    Gamma: 'Γ', Delta: 'Δ', Theta: 'Θ', Lambda: 'Λ', Xi: 'Ξ', Pi: 'Π', Sigma: 'Σ', Upsilon: 'Υ', Phi: 'Φ', Psi: 'Ψ', Omega: 'Ω',
    hbar: 'ℏ', ell: 'ℓ', Re: 'ℜ', Im: 'ℑ', aleph: 'ℵ', wp: '℘', infty: '∞', partial: '∂', nabla: '∇', emptyset: '∅', varnothing: '∅' };
  const OPS = { times: '×', cdot: '⋅', ast: '∗', star: '⋆', pm: '±', mp: '∓', div: '÷', le: '≤', leq: '≤', ge: '≥', geq: '≥', ll: '≪', gg: '≫', ne: '≠', neq: '≠', approx: '≈', equiv: '≡', sim: '∼', simeq: '≃', cong: '≅', propto: '∝', doteq: '≐',
    sum: '∑', prod: '∏', coprod: '∐', int: '∫', iint: '∬', iiint: '∭', oint: '∮', bigcup: '⋃', bigcap: '⋂', bigoplus: '⨁', bigotimes: '⨂',
    to: '→', rightarrow: '→', leftarrow: '←', gets: '←', leftrightarrow: '↔', Rightarrow: '⇒', Leftarrow: '⇐', Leftrightarrow: '⇔', iff: '⇔', implies: '⇒', mapsto: '↦', uparrow: '↑', downarrow: '↓', longrightarrow: '⟶', longleftarrow: '⟵',
    in: '∈', notin: '∉', ni: '∋', subset: '⊂', subseteq: '⊆', supset: '⊃', supseteq: '⊇', cup: '∪', cap: '∩', setminus: '∖', forall: '∀', exists: '∃', nexists: '∄', neg: '¬', lnot: '¬', land: '∧', wedge: '∧', lor: '∨', vee: '∨',
    oplus: '⊕', otimes: '⊗', odot: '⊙', perp: '⊥', parallel: '∥', mid: '∣', angle: '∠', triangle: '△', square: '□', top: '⊤', bot: '⊥', vdash: '⊢', models: '⊨',
    ldots: '…', dots: '…', cdots: '⋯', vdots: '⋮', ddots: '⋱', circ: '∘', bullet: '∙', degree: '°', prime: '′', therefore: '∴', because: '∵',
    langle: '⟨', rangle: '⟩', lfloor: '⌊', rfloor: '⌋', lceil: '⌈', rceil: '⌉', vert: '|', Vert: '‖', lbrace: '{', rbrace: '}',
    lim: 'lim', limsup: 'lim sup', liminf: 'lim inf', sup: 'sup', inf: 'inf', max: 'max', min: 'min', arg: 'arg', det: 'det', dim: 'dim', ker: 'ker', gcd: 'gcd', deg: 'deg', Pr: 'Pr', hom: 'hom',
    sin: 'sin', cos: 'cos', tan: 'tan', cot: 'cot', sec: 'sec', csc: 'csc', arcsin: 'arcsin', arccos: 'arccos', arctan: 'arctan', sinh: 'sinh', cosh: 'cosh', tanh: 'tanh', log: 'log', lg: 'lg', ln: 'ln', exp: 'exp' };
  const BIG = new Set(['∑', '∏', '∐', '⋃', '⋂', '⨁', '⨂', 'lim', 'lim sup', 'lim inf', 'sup', 'inf', 'max', 'min']);   // limits go above/below in display math
  const ACCENT = { hat: '^', widehat: '^', bar: '¯', overline: '¯', vec: '→', overrightarrow: '→', tilde: '~', widetilde: '~', dot: '˙', ddot: '¨', check: 'ˇ', breve: '˘' };
  const FENCES = { matrix: ['', ''], pmatrix: ['(', ')'], bmatrix: ['[', ']'], Bmatrix: ['{', '}'], vmatrix: ['|', '|'], Vmatrix: ['‖', '‖'], cases: ['{', ''], aligned: ['', ''], align: ['', ''], array: ['', ''], smallmatrix: ['', ''] };
  // Unicode mathematical letters (MathML Core only renders mathvariant="normal")
  const LETTER_EXC = {
    bb: { C: 'ℂ', H: 'ℍ', N: 'ℕ', P: 'ℙ', Q: 'ℚ', R: 'ℝ', Z: 'ℤ' },
    cal: { B: 'ℬ', E: 'ℰ', F: 'ℱ', H: 'ℋ', I: 'ℐ', L: 'ℒ', M: 'ℳ', R: 'ℛ', e: 'ℯ', g: 'ℊ', o: 'ℴ' },
    frak: { C: 'ℭ', H: 'ℌ', I: 'ℑ', R: 'ℜ', Z: 'ℨ' },
  };
  const LETTER_BASE = { bf: [0x1D400, 0x1D41A, 0x1D7CE], it: [0x1D434, 0x1D44E, null], bb: [0x1D538, 0x1D552, 0x1D7D8], cal: [0x1D49C, 0x1D4B6, null], frak: [0x1D504, 0x1D51E, null], sf: [0x1D5A0, 0x1D5BA, 0x1D7E2], tt: [0x1D670, 0x1D68A, 0x1D7F6] };
  const STYLE_CMD = { mathbf: 'bf', boldsymbol: 'bf', mathit: 'it', mathbb: 'bb', mathcal: 'cal', mathscr: 'cal', mathfrak: 'frak', mathsf: 'sf', mathtt: 'tt' };
  function styled(text, kind) {
    const [up, lo, dig] = LETTER_BASE[kind], exc = LETTER_EXC[kind] || {};
    let out = '';
    for (const ch of text) {
      if (exc[ch]) out += exc[ch];
      else if (ch >= 'A' && ch <= 'Z') out += String.fromCodePoint(up + ch.charCodeAt(0) - 65);
      else if (ch >= 'a' && ch <= 'z') out += kind === 'it' && ch === 'h' ? 'ℎ' : String.fromCodePoint(lo + ch.charCodeAt(0) - 97);
      else if (ch >= '0' && ch <= '9' && dig) out += String.fromCodePoint(dig + ch.charCodeAt(0) - 48);
      else out += ch;
    }
    return out;
  }
  const SPACE = { ',': '0.17em', ':': '0.22em', ';': '0.28em', ' ': '0.25em', '!': '-0.17em', quad: '1em', qquad: '2em', enspace: '0.5em', thinspace: '0.17em' };
  function m(tag, kids, text) { const e = document.createElementNS(MML, tag); if (text != null) e.textContent = text; for (const k of kids || []) e.append(k); return e; }
  function mattr(e, attrs) { for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); return e; }
  function parseTex(src, display, shared) {
    const W = shared || { work: 0, depth: 0 };
    let i = 0;
    const peek = () => src[i];
    const skip = () => { while (src[i] === ' ') i++; };
    function rawGroup() {          // {…} as text, braces balanced
      skip(); if (src[i] !== '{') { const c = src[i] || ''; i++; return c; }
      let d = 0, j = i;
      for (; j < src.length; j++) { if (src[j] === '\\') { j++; continue; } if (src[j] === '{') d++; else if (src[j] === '}' && --d === 0) break; }
      const t = src.slice(i + 1, j); i = Math.min(src.length, j + 1); return t;
    }
    function group() {             // {…} or one atom
      skip();
      if (src[i] === '{') { i++; const r = seq('}'); i++; return r; }
      return atom() || m('mrow');
    }
    function env(name) {           // \begin{name} … \end{name} as a table
      const endTag = '\\end{' + name + '}', beginTag = '\\begin{' + name + '}';
      let d = 1, j = i;
      while (d > 0) {
        const e = src.indexOf(endTag, j), b = src.indexOf(beginTag, j);
        if (e < 0) { j = src.length; break; }
        if (b >= 0 && b < e) { d++; j = b + beginTag.length; } else { d--; j = e + (d ? endTag.length : 0); }
      }
      let body = src.slice(i, j); i = Math.min(src.length, j + endTag.length);
      if (name === 'array') body = body.replace(/^\s*\{[^}]*\}/, '');            // column spec
      const split = (t, sep) => {    // split at sep outside braces and nested environments
        const out = []; let dd = 0, last = 0;
        for (let k = 0; k < t.length; k++) {
          if (t.startsWith('\\begin', k)) dd++; else if (t.startsWith('\\end', k)) dd--;
          else if (t[k] === '{') dd++; else if (t[k] === '}') dd--;
          else if (dd === 0 && t.startsWith(sep, k) && !(sep === '&' && t[k - 1] === '\\')) { out.push(t.slice(last, k)); last = k + sep.length; k += sep.length - 1; }
          else if (t[k] === '\\' && sep !== '\\\\') k++;
        }
        out.push(t.slice(last)); return out;
      };
      const rows = split(body, '\\\\').filter((r, k, a) => r.trim() || k < a.length - 1).slice(0, 50);
      const table = m('mtable');
      const left = name === 'cases' || name === 'aligned' || name === 'align';
      if (left) mattr(table, { columnalign: name === 'cases' ? 'left left' : 'right left' });
      for (const r of rows) {
        const tr = m('mtr');
        for (const c of split(r, '&').slice(0, 20)) tr.append(m('mtd', [parseTex(c, display, W)]));
        table.append(tr);
      }
      const [l, rr] = FENCES[name] || ['', ''];
      if (!l && !rr) return table;
      const row = m('mrow');
      if (l) row.append(mattr(m('mo', [], l), { stretchy: 'true' }));
      row.append(table);
      if (rr) row.append(mattr(m('mo', [], rr), { stretchy: 'true' }));
      return row;
    }
    function atom() {
      if (++W.work > 4000) throw new Error('too long');
      skip();
      const c = peek(); if (c === undefined || c === '}') return null;
      if (c === '{') { i++; const r = seq('}'); i++; return r; }
      if (c === '\\') {
        i++; let name = '';
        while (i < src.length && /[A-Za-z]/.test(src[i])) name += src[i++];
        if (!name) {
          const ch = src[i++] || '';
          if (SPACE[ch]) return mattr(m('mspace'), { width: SPACE[ch] });
          if (ch === '|') return m('mo', [], '‖');
          return m('mo', [], ch);
        }
        if (name === 'frac' || name === 'dfrac' || name === 'tfrac') { const a = group(), b = group(); return m('mfrac', [a, b]); }
        if (name === 'binom') { const a = group(), b = group(); return m('mrow', [m('mo', [], '('), mattr(m('mfrac', [a, b]), { linethickness: '0' }), m('mo', [], ')')]); }
        if (name === 'sqrt') {
          if (src[i] === '[') { const j = src.indexOf(']', i); const idx = src.slice(i + 1, j < 0 ? i + 1 : j); i = j < 0 ? i + 1 : j + 1; return m('mroot', [group(), parseTex(idx, false, W)]); }
          return m('msqrt', [group()]);
        }
        if (name === 'text' || name === 'mathrm' || name === 'textrm' || name === 'operatorname' || name === 'textit' || name === 'textbf') {
          const t = rawGroup();
          if (name === 'operatorname') return m('mi', [], t);
          return m('mtext', [], name === 'textbf' ? styled(t, 'bf') : name === 'textit' ? styled(t, 'it') : t);
        }
        if (STYLE_CMD[name]) {
          const t = rawGroup();
          if (/\\/.test(t)) return group();      // a command inside: draw it unstyled
          return m('mi', [], styled(t, STYLE_CMD[name]));
        }
        if (ACCENT[name]) { const base = group(); return mattr(m('mover', [base, mattr(m('mo', [], ACCENT[name]), { stretchy: name.startsWith('wide') || name === 'overline' || name === 'overrightarrow' ? 'true' : 'false' })]), { accent: 'true' }); }
        if (name === 'underline') return mattr(m('munder', [group(), mattr(m('mo', [], '_'), { stretchy: 'true' })]), { accentunder: 'true' });
        if (name === 'overset' || name === 'stackrel') { const top = group(), base = group(); return m('mover', [base, top]); }
        if (name === 'underset') { const bot = group(), base = group(); return m('munder', [base, bot]); }
        if (name === 'overbrace') return m('mover', [group(), mattr(m('mo', [], '⏞'), { stretchy: 'true' })]);
        if (name === 'underbrace') return m('munder', [group(), mattr(m('mo', [], '⏟'), { stretchy: 'true' })]);
        if (name === 'begin') { const env0 = rawGroup().trim(); return env(env0); }
        if (name === 'end') { rawGroup(); return m('mrow'); }
        if (name === 'left' || name === 'right' || name === 'bigl' || name === 'bigr' || name === 'big' || name === 'Big' || name === 'Bigl' || name === 'Bigr') {
          skip(); let ch;
          if (src[i] === '\\') { i++; let nm = ''; while (i < src.length && /[A-Za-z]/.test(src[i])) nm += src[i++]; ch = nm ? (OPS[nm] || '') : src[i++]; if (ch === '|') ch = '‖'; }
          else ch = src[i++];
          return mattr(m('mo', [], ch === '.' ? '' : (ch || '')), { stretchy: 'true' });
        }
        if (SPACE[name]) return mattr(m('mspace'), { width: SPACE[name] });
        if (name === 'not') { const nx = atom(); if (nx) nx.textContent = nx.textContent + '̸'; return nx || m('mrow'); }
        if (GREEK[name]) return m('mi', [], GREEK[name]);
        if (OPS[name]) {
          const t = OPS[name], word = /^[a-z][a-z ]+$/.test(t);
          const e = m(word ? 'mi' : 'mo', [], t);
          if (word) e.setAttribute('mathvariant', 'normal');
          if (BIG.has(t) || /^[∫∬∭∮]$/.test(t)) e.big = true;
          return e;
        }
        return m('mtext', [], '\\' + name);
      }
      if (/[0-9.]/.test(c)) { let n = ''; while (i < src.length && /[0-9.]/.test(src[i])) n += src[i++]; return m('mn', [], n); }
      if (/[A-Za-z]/.test(c)) { i++; return m('mi', [], c); }
      if (c === "'") { i++; return m('mo', [], '′'); }
      i++; return m('mo', [], c);
    }
    function seq(close) {
      if (++W.depth > 20) throw new Error('nested too deeply');
      const row = m('mrow');
      while (i < src.length && src[i] !== close) {
        let base = atom(); if (!base) break;
        while (src[i] === '^' || src[i] === '_') {
          const op = src[i++], arg = group();
          const under = display && base.big && !/^[∫∬∭∮]$/.test(base.textContent);   // ∑ with limits above and below
          if (op === '_' && src[i] === '^') { i++; base = m(under ? 'munderover' : 'msubsup', [base, arg, group()]); }
          else if (op === '^' && src[i] === '_') { i++; const sub = group(); base = m(under ? 'munderover' : 'msubsup', [base, sub, arg]); }
          else base = m(op === '^' ? (under ? 'mover' : 'msup') : (under ? 'munder' : 'msub'), [base, arg]);
        }
        row.append(base);
      }
      W.depth--; return row;
    }
    return seq(undefined);
  }
  function math(src, block) {
    src = String(src).slice(0, 2000);
    try {
      const e = m('math', [parseTex(src, !!block)]);
      if (block) e.setAttribute('display', 'block');
      e.setAttribute('aria-label', src);
      return e;
    } catch (_) { const c = document.createElement('code'); c.textContent = src; return c; }
  }

  root.CANViz = { chart, flow, math, parseChart, parseFlow };
})(window);
