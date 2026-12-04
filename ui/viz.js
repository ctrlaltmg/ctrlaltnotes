/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* Charts, flowcharts and math for the Markdown preview.
 * Same rules as md.js: every node is built with createElement(NS)/textContent, there are no
 * HTML strings, no inline styles (colours come from CSS classes in app.css) and nothing is
 * loaded from anywhere. Every input is bounded so a hostile note cannot make rendering slow.
 *
 *   ```chart                 ```flow                    $x^2$ inline, or a block:
 *   type: bar|line|pie       Start -> Check             $$
 *   title: Sales             Check -> Done : yes        \frac{a}{b} + \sqrt{x}
 *   series: 2025, 2026       Check -> Fix : no          $$
 *   Jan: 10, 12              Fix -> Check
 *   Feb: 14, 18              ```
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
  const clip = (t, n) => (t.length > n ? t.slice(0, n - 1) + '…' : t);
  function fail(msg) { const e = document.createElement('div'); e.className = 'viz-err'; e.textContent = msg; return e; }
  function figure(svg, title, kind) {
    const f = document.createElement('figure'); f.className = 'viz viz-' + kind; f.append(svg);
    if (title) { const c = document.createElement('figcaption'); c.textContent = title; f.append(c); }
    return f;
  }

  /* ---------------- charts ---------------- */
  const MAX_ROWS = 60, MAX_SERIES = 6;
  function parseChart(text) {
    const spec = { type: 'bar', title: '', series: [], rows: [] };
    for (const raw of text.split('\n').slice(0, 200)) {
      const line = raw.trim(); if (!line || line.startsWith('#')) continue;
      const i = line.lastIndexOf(':'); if (i <= 0) throw new Error('each line needs "label: value"');
      const k = line.slice(0, i).trim(), v = line.slice(i + 1).trim(), kl = k.toLowerCase();
      if (kl === 'type') { if (!['bar', 'line', 'pie'].includes(v.toLowerCase())) throw new Error('type must be bar, line or pie'); spec.type = v.toLowerCase(); continue; }
      if (kl === 'title') { spec.title = clip(v, 120); continue; }
      if (kl === 'series') { spec.series = v.split(',').map((x) => clip(x.trim(), 40)).slice(0, MAX_SERIES); continue; }
      const vals = v.split(',').map((x) => Number(x.trim().replace(/\s/g, '')));
      if (!vals.length || vals.some((x) => !Number.isFinite(x))) throw new Error('"' + clip(k, 30) + '" needs numbers');
      if (spec.rows.length >= MAX_ROWS) throw new Error('at most ' + MAX_ROWS + ' rows');
      spec.rows.push({ label: clip(k, 40), vals: vals.slice(0, MAX_SERIES) });
    }
    if (!spec.rows.length) throw new Error('no data rows');
    spec.n = Math.max(...spec.rows.map((r) => r.vals.length));
    return spec;
  }
  function niceMax(v) { if (v <= 0) return 1; const p = Math.pow(10, Math.floor(Math.log10(v))); for (const m of [1, 2, 2.5, 5, 10]) if (m * p >= v) return m * p; return 10 * p; }
  function legend(svg, names, x, y) {
    names.forEach((n, k) => {
      svg.append(s('rect', { x: x + k * 110, y: y - 9, width: 10, height: 10, rx: 2, class: 'c' + (k % MAX_SERIES + 1) }));
      svg.append(s('text', { x: x + k * 110 + 15, y, class: 'viz-l' }, clip(n, 14)));
    });
  }
  function chart(text) {
    let spec; try { spec = parseChart(text); } catch (e) { return fail('Chart: ' + e.message); }
    const W = 560, H = 300, id = ++uid;
    const svg = s('svg', { viewBox: '0 0 ' + W + ' ' + H, role: 'img', 'aria-labelledby': 'vt' + id, class: 'viz-svg' });
    svg.append(s('title', { id: 'vt' + id }, spec.title || (spec.type + ' chart')));
    svg.append(s('desc', {}, spec.rows.map((r) => r.label + ': ' + r.vals.map(fmt).join(', ')).join('; ')));
    const names = spec.series.length ? spec.series : (spec.n > 1 ? Array.from({ length: spec.n }, (_, k) => 'Series ' + (k + 1)) : []);
    if (spec.type === 'pie') {
      const vals = spec.rows.map((r) => Math.max(0, r.vals[0])), total = vals.reduce((a, b) => a + b, 0);
      if (total <= 0) return fail('Chart: a pie needs positive values');
      const cx = 150, cy = 150, R = 120; let a0 = -Math.PI / 2;
      spec.rows.forEach((r, k) => {
        const frac = vals[k] / total; if (frac <= 0) return;
        const cls = 'c' + (k % MAX_SERIES + 1);
        if (frac >= 0.9999) svg.append(s('circle', { cx, cy, r: R, class: cls }));
        else {
          const a1 = a0 + frac * 2 * Math.PI, large = frac > 0.5 ? 1 : 0;
          const p = (a) => (cx + R * Math.cos(a)).toFixed(2) + ' ' + (cy + R * Math.sin(a)).toFixed(2);
          svg.append(s('path', { d: 'M' + cx + ' ' + cy + ' L' + p(a0) + ' A' + R + ' ' + R + ' 0 ' + large + ' 1 ' + p(a1) + ' Z', class: cls + ' viz-slice' }));
          a0 = a1;
        }
      });
      spec.rows.slice(0, 14).forEach((r, k) => {
        const y = 40 + k * 18;
        svg.append(s('rect', { x: 300, y: y - 9, width: 10, height: 10, rx: 2, class: 'c' + (k % MAX_SERIES + 1) }));
        svg.append(s('text', { x: 316, y, class: 'viz-l' }, clip(r.label, 22) + ' · ' + Math.round(vals[k] / total * 100) + '%'));
      });
      return figure(svg, spec.title, 'chart');
    }
    const all = spec.rows.flatMap((r) => r.vals), lo = Math.min(0, ...all), hi = niceMax(Math.max(...all, 0));
    const lo2 = lo < 0 ? -niceMax(-lo) : 0;
    const L = 48, T = 20, PW = W - L - 16, PH = H - T - (names.length ? 64 : 44);
    const Y = (v) => T + PH - (v - lo2) / (hi - lo2) * PH;
    for (let k = 0; k <= 4; k++) {
      const v = lo2 + (hi - lo2) * k / 4, y = Y(v);
      svg.append(s('line', { x1: L, x2: L + PW, y1: y, y2: y, class: 'viz-grid' }));
      svg.append(s('text', { x: L - 6, y: y + 4, class: 'viz-l viz-r' }, fmt(v)));
    }
    const step = PW / spec.rows.length;
    spec.rows.forEach((r, i) => {
      const x = L + step * i + step / 2;
      if (spec.rows.length <= 16 || i % Math.ceil(spec.rows.length / 16) === 0) svg.append(s('text', { x, y: T + PH + 16, class: 'viz-l viz-c' }, clip(r.label, 10)));
    });
    if (spec.type === 'bar') {
      const bw = Math.max(2, (step * 0.75) / spec.n);
      spec.rows.forEach((r, i) => r.vals.forEach((v, k) => {
        const x = L + step * i + step * 0.125 + k * bw, y0 = Y(0), y = Y(v);
        const rect = s('rect', { x: x.toFixed(2), y: Math.min(y, y0).toFixed(2), width: (bw - 1).toFixed(2), height: Math.max(0.5, Math.abs(y0 - y)).toFixed(2), class: 'c' + (k + 1) });
        rect.append(s('title', {}, r.label + (names[k] ? ' · ' + names[k] : '') + ': ' + fmt(v))); svg.append(rect);
      }));
    } else {
      for (let k = 0; k < spec.n; k++) {
        const pts = spec.rows.map((r, i) => (r.vals[k] === undefined ? null : [L + step * i + step / 2, Y(r.vals[k])])).filter(Boolean);
        svg.append(s('polyline', { points: pts.map((p) => p[0].toFixed(2) + ',' + p[1].toFixed(2)).join(' '), class: 'viz-line s' + (k + 1) }));
        pts.forEach((p) => svg.append(s('circle', { cx: p[0].toFixed(2), cy: p[1].toFixed(2), r: 3, class: 'c' + (k + 1) })));
      }
    }
    svg.append(s('line', { x1: L, x2: L + PW, y1: Y(0), y2: Y(0), class: 'viz-axis' }));
    if (names.length) legend(svg, names, L, H - 14);
    return figure(svg, spec.title, 'chart');
  }

  /* ---------------- flowcharts ---------------- */
  const MAX_NODES = 60, MAX_EDGES = 120;
  function parseFlow(text) {
    const nodes = new Map(), edges = [];
    const node = (name) => {
      name = clip(name.trim(), 60); if (!name) throw new Error('empty box name');
      if (!nodes.has(name)) { if (nodes.size >= MAX_NODES) throw new Error('at most ' + MAX_NODES + ' boxes'); nodes.set(name, { name, i: nodes.size }); }
      return nodes.get(name);
    };
    for (const raw of text.split('\n').slice(0, 300)) {
      let line = raw.trim(); if (!line || line.startsWith('#')) continue;
      let label = '';
      const parts = line.split('->');
      if (parts.length === 1) { node(line); continue; }
      const last = parts[parts.length - 1], c = last.lastIndexOf(':');
      if (c >= 0) { label = clip(last.slice(c + 1).trim(), 30); parts[parts.length - 1] = last.slice(0, c); }
      for (let k = 0; k + 1 < parts.length; k++) {
        if (edges.length >= MAX_EDGES) throw new Error('at most ' + MAX_EDGES + ' arrows');
        edges.push({ a: node(parts[k]), b: node(parts[k + 1]), label: k + 2 === parts.length ? label : '' });
      }
    }
    if (!nodes.size) throw new Error('no boxes');
    return { nodes: [...nodes.values()], edges };
  }
  function flow(text) {
    let g; try { g = parseFlow(text); } catch (e) { return fail('Flowchart: ' + e.message); }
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
    const rows = []; g.nodes.forEach((n) => { (rows[level.get(n)] = rows[level.get(n)] || []).push(n); });
    const BH = 34, GAPX = 28, GAPY = 58, charW = 7.2;
    const width = (n) => Math.min(190, Math.max(70, n.name.length * charW + 24));
    let W = 0; rows.forEach((r) => { W = Math.max(W, r.reduce((a, n) => a + width(n), 0) + GAPX * (r.length - 1)); });
    W += 80; const pos = new Map();
    rows.forEach((r, y) => {
      const total = r.reduce((a, n) => a + width(n), 0) + GAPX * (r.length - 1); let x = (W - total) / 2;
      r.forEach((n) => { pos.set(n, { x, y: 16 + y * (BH + GAPY), w: width(n) }); x += width(n) + GAPX; });
    });
    const H = 16 + rows.length * (BH + GAPY) - GAPY + 16, id = ++uid;
    const svg = s('svg', { viewBox: '0 0 ' + W.toFixed(0) + ' ' + H.toFixed(0), role: 'img', 'aria-labelledby': 'vt' + id, class: 'viz-svg' });
    svg.append(s('title', { id: 'vt' + id }, 'Flowchart'));
    svg.append(s('desc', {}, g.edges.map((e) => e.a.name + ' to ' + e.b.name + (e.label ? ' (' + e.label + ')' : '')).join('; ')));
    const defs = s('defs'), mk = s('marker', { id: 'va' + id, viewBox: '0 0 10 10', refX: 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: 'auto-start-reverse' });
    mk.append(s('path', { d: 'M0 0 L10 5 L0 10 z', class: 'viz-arrow' })); defs.append(mk); svg.append(defs);
    for (const e of g.edges) {
      const a = pos.get(e.a), b = pos.get(e.b);
      let d, lx, ly;
      if (back.has(e) || e.a === e.b || pos.get(e.b).y <= a.y) {
        const x1 = a.x + a.w, y1 = a.y + BH / 2, x2 = b.x + b.w, y2 = b.y + BH / 2, bend = Math.max(x1, x2) + 34;
        d = 'M' + x1 + ' ' + y1 + ' C' + bend + ' ' + y1 + ' ' + bend + ' ' + y2 + ' ' + (x2 + 2) + ' ' + y2; lx = bend - 4; ly = (y1 + y2) / 2;
      } else {
        const x1 = a.x + a.w / 2, y1 = a.y + BH, x2 = b.x + b.w / 2, y2 = b.y - 2;
        d = 'M' + x1.toFixed(1) + ' ' + y1 + ' C' + x1.toFixed(1) + ' ' + (y1 + 30) + ' ' + x2.toFixed(1) + ' ' + (y2 - 30) + ' ' + x2.toFixed(1) + ' ' + y2; lx = (x1 + x2) / 2; ly = (y1 + y2) / 2;
      }
      svg.append(s('path', { d, class: 'viz-edge', 'marker-end': 'url(#va' + id + ')' }));
      if (e.label) svg.append(s('text', { x: lx.toFixed(1), y: (ly + 4).toFixed(1), class: 'viz-l viz-c viz-elabel' }, e.label));
    }
    for (const n of g.nodes) {
      const p = pos.get(n);
      svg.append(s('rect', { x: p.x.toFixed(1), y: p.y, width: p.w.toFixed(1), height: BH, rx: 8, class: 'viz-box' }));
      svg.append(s('text', { x: (p.x + p.w / 2).toFixed(1), y: p.y + BH / 2 + 4, class: 'viz-t viz-c' }, clip(n.name, 24)));
    }
    return figure(svg, '', 'flow');
  }

  /* ---------------- math (a TeX subset as MathML) ---------------- */
  const GREEK = { alpha: 'α', beta: 'β', gamma: 'γ', delta: 'δ', epsilon: 'ε', varepsilon: 'ε', zeta: 'ζ', eta: 'η', theta: 'θ', iota: 'ι', kappa: 'κ', lambda: 'λ', mu: 'μ', nu: 'ν', xi: 'ξ', pi: 'π', rho: 'ρ', sigma: 'σ', tau: 'τ', upsilon: 'υ', phi: 'φ', varphi: 'φ', chi: 'χ', psi: 'ψ', omega: 'ω',
    Gamma: 'Γ', Delta: 'Δ', Theta: 'Θ', Lambda: 'Λ', Xi: 'Ξ', Pi: 'Π', Sigma: 'Σ', Phi: 'Φ', Psi: 'Ψ', Omega: 'Ω' };
  const OPS = { times: '×', cdot: '·', pm: '±', mp: '∓', div: '÷', le: '≤', leq: '≤', ge: '≥', geq: '≥', ne: '≠', neq: '≠', approx: '≈', equiv: '≡', sim: '∼', propto: '∝',
    infty: '∞', sum: '∑', prod: '∏', int: '∫', oint: '∮', partial: '∂', nabla: '∇', to: '→', rightarrow: '→', leftarrow: '←', Rightarrow: '⇒', Leftrightarrow: '⇔', iff: '⇔', implies: '⇒',
    in: '∈', notin: '∉', subset: '⊂', subseteq: '⊆', cup: '∪', cap: '∩', forall: '∀', exists: '∃', emptyset: '∅', neg: '¬', land: '∧', lor: '∨', ldots: '…', cdots: '⋯', circ: '∘', degree: '°', prime: '′',
    lim: 'lim', sin: 'sin', cos: 'cos', tan: 'tan', log: 'log', ln: 'ln', exp: 'exp', max: 'max', min: 'min' };
  function m(tag, kids, text) { const e = document.createElementNS(MML, tag); if (text != null) e.textContent = text; for (const k of kids || []) e.append(k); return e; }
  function parseTex(src) {
    let i = 0, depth = 0, work = 0;
    const peek = () => src[i];
    function group() {             // {…} or one atom
      while (src[i] === ' ') i++;
      if (src[i] === '{') { i++; const r = seq('}'); i++; return r; }
      return atom() || m('mrow');
    }
    function atom() {
      if (++work > 4000) throw new Error('too long');
      while (src[i] === ' ') i++;
      const c = peek(); if (c === undefined || c === '}') return null;
      if (c === '{') { i++; const r = seq('}'); i++; return r; }
      if (c === '\\') {
        i++; let name = '';
        while (i < src.length && /[A-Za-z]/.test(src[i])) name += src[i++];
        if (!name) { const ch = src[i++] || ''; return ch === ',' || ch === ' ' || ch === ';' ? m('mspace') : m('mo', [], ch); }
        if (name === 'frac') { const a = group(), b = group(); return m('mfrac', [a, b]); }
        if (name === 'sqrt') {
          if (src[i] === '[') { const j = src.indexOf(']', i); const idx = src.slice(i + 1, j < 0 ? i + 1 : j); i = j < 0 ? i + 1 : j + 1; return m('mroot', [group(), parseTex(idx)]); }
          return m('msqrt', [group()]);
        }
        if (name === 'text' || name === 'mathrm') { while (src[i] === ' ') i++; if (src[i] === '{') { const j = src.indexOf('}', i); const t = src.slice(i + 1, j < 0 ? src.length : j); i = j < 0 ? src.length : j + 1; return m('mtext', [], t); } return m('mtext'); }
        if (name === 'left' || name === 'right') { while (src[i] === ' ') i++; const ch = src[i] === '\\' ? (i++, src[i++]) : src[i++]; return m('mo', [], ch === '.' ? '' : (ch || '')); }
        if (name === 'quad' || name === 'qquad') return m('mspace');
        if (GREEK[name]) return m('mi', [], GREEK[name]);
        if (OPS[name]) return m(/^[a-z]{2,}$/.test(OPS[name]) ? 'mi' : 'mo', [], OPS[name]);
        return m('mtext', [], '\\' + name);
      }
      if (/[0-9.]/.test(c)) { let n = ''; while (i < src.length && /[0-9.]/.test(src[i])) n += src[i++]; return m('mn', [], n); }
      if (/[A-Za-z]/.test(c)) { i++; return m('mi', [], c); }
      i++; return m('mo', [], c);
    }
    function seq(close) {
      if (++depth > 20) throw new Error('nested too deeply');
      const row = m('mrow');
      while (i < src.length && src[i] !== close) {
        let base = atom(); if (!base) break;
        while (src[i] === '^' || src[i] === '_') {
          const op = src[i++], arg = group();
          if (op === '_' && src[i] === '^') { i++; base = m('msubsup', [base, arg, group()]); }
          else base = m(op === '^' ? 'msup' : 'msub', [base, arg]);
        }
        row.append(base);
      }
      depth--; return row;
    }
    return seq(undefined);
  }
  function math(src, block) {
    src = String(src).slice(0, 2000);
    try {
      const e = m('math', [parseTex(src)]);
      if (block) e.setAttribute('display', 'block');
      e.setAttribute('aria-label', src);
      return e;
    } catch (_) { const c = document.createElement('code'); c.textContent = src; return c; }
  }

  root.CANViz = { chart, flow, math, parseChart, parseFlow };
})(window);
