/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: drawing in a note. A drawing is a ```drawing block in the note's Markdown
 * (format in ink.js), so it is encrypted, versioned and synced like the rest of the note. This
 * module opens one full screen to draw with a finger, a pen (Apple Pencil, a stylus: with
 * pressure) or a mouse, and turns handwriting into text where the device can do that itself
 * (Apple Vision on iPhone and iPad: on the device, nothing is sent anywhere). */
import { A, S, h, showToast, toast } from './core.js';
import { tr } from './i18n.js';
import { svgIcon } from './sidebar.js';

const INK = () => window.CANInk;
/** @typedef {{ c: string, w: number, p: boolean, pts: number[][] }} Stroke */
const WIDTHS = [3, 6, 12];
/* Largest drawing kept (characters of its block): the note stays quick to open and sync. */
const MAX_CHARS = 200000;
/* A pen was used on this device: from then on a finger on the page is a resting palm, not ink. */
let penSeen = false;
let last = { tool: 'pen', c: 'k', w: 6 };          // the tools stay as they were left

/* A new drawing's size: taller than wide on a phone held upright. */
export function newBlock() {
  const tall = window.innerHeight > window.innerWidth * 1.2;
  return INK().block(1000, tall ? 1300 : 650);
}

const I = {
  pen: () => svgIcon(['path', { d: 'M4 20l1-4L16 5l3 3L8 19z' }], ['path', { d: 'M14 7l3 3' }]),
  eraser: () => svgIcon(['path', { d: 'M8 20h12M5 15l9-9 5 5-8 8H8z' }], ['path', { d: 'm9 11 5 5' }]),
  select: () => svgIcon(['path', { d: 'M4 8V4h4M16 4h4v4M20 16v4h-4M8 20H4v-4', 'stroke-dasharray': '0' }]),
  undo: () => svgIcon(['path', { d: 'M9 14 4 9l5-5' }], ['path', { d: 'M4 9h10a6 6 0 0 1 0 12h-3' }]),
  redo: () => svgIcon(['path', { d: 'm15 14 5-5-5-5' }], ['path', { d: 'M20 9H10a6 6 0 0 0 0 12h3' }]),
  text: () => svgIcon(['path', { d: 'M4 6h10M9 6v12' }], ['path', { d: 'M15 13h6M18 13v5' }]),
  trash: () => svgIcon(['path', { d: 'M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13' }]),
};

/* Is the point (x, y) within r of the segment a-b? */
function near(x, y, a, b, r) {
  const dx = b[0] - a[0], dy = b[1] - a[1], l2 = dx * dx + dy * dy;
  const t = l2 ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / l2)) : 0;
  return Math.hypot(x - a[0] - t * dx, y - a[1] - t * dy) <= r;
}
function hits(s, x, y, r) {
  const P = s.pts, rr = r + s.w / 2;
  if (P.length === 1) return Math.hypot(P[0][0] - x, P[0][1] - y) <= rr;
  for (let i = 1; i < P.length; i++) if (near(x, y, P[i - 1], P[i], rr)) return true;
  return false;
}
function bbox(strokes) {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const s of strokes) for (const p of s.pts) { x0 = Math.min(x0, p[0] - s.w); y0 = Math.min(y0, p[1] - s.w); x1 = Math.max(x1, p[0] + s.w); y1 = Math.max(y1, p[1] + s.w); }
  return { x0, y0, x1, y1 };
}

/* The strokes as a black-on-white picture (PNG, base64), for handwriting recognition.
 * Text recognisers read letters best at a small size with firm lines, whatever size they were
 * drawn at, so the picture is scaled to make a typical stroke about 70 pixels across, with lines
 * at least 3 pixels wide. (Drawn big and thin, Apple Vision reads nothing.) */
export function picture(strokes) {
  const b = bbox(strokes);
  const sizes = strokes.map((s) => { const e = bbox([s]); return Math.max(e.x1 - e.x0, e.y1 - e.y0); }).sort((x, y) => x - y);
  const typical = Math.max(10, sizes[Math.floor(sizes.length / 2)] || 10);
  const pad = Math.max(24, 0.15 * Math.max(b.x1 - b.x0, b.y1 - b.y0));
  const w = b.x1 - b.x0 + 2 * pad, hgt = b.y1 - b.y0 + 2 * pad;
  const k = Math.min(70 / typical, 2400 / w, 2400 / hgt);
  const c = document.createElement('canvas'); c.width = Math.max(1, Math.round(w * k)); c.height = Math.max(1, Math.round(hgt * k));
  const g = /** @type {CanvasRenderingContext2D} */ (c.getContext('2d'));
  g.fillStyle = '#fff'; g.fillRect(0, 0, c.width, c.height);
  g.setTransform(k, 0, 0, k, (pad - b.x0) * k, (pad - b.y0) * k);
  for (const s of strokes) paintStroke(g, s, '#000', 3 / k);
  return c.toDataURL('image/png').replace(/^data:image\/png;base64,/, '');
}
function paintStroke(g, s, color, least = 0) {
  const p = new Path2D(INK().path(s));
  if (s.p) { g.fillStyle = color; g.fill(p); if (least) { g.strokeStyle = color; g.lineWidth = least; g.stroke(p); } }
  else { g.strokeStyle = color; g.lineWidth = Math.max(s.w, least); g.lineCap = 'round'; g.lineJoin = 'round'; g.stroke(p); }
}

/* Recognised text as Markdown that keeps its lines: in Markdown a single line break joins two lines
 * into one, so each line that another follows ends with a backslash, a hard line break (CommonMark,
 * also read by Obsidian). A blank line still starts a new paragraph. */
function lines(text) {
  const l = String(text).trim().split('\n').map((x) => x.trimEnd());
  return l.map((x, i) => (x && l[i + 1] && !x.endsWith('\\') ? x + '\\' : x)).join('\n');
}

/* Open a drawing to draw in. `code` is the block's text; `save(code, text)` is told the new text
 * of the block (null: the drawing is removed) and recognised text to put below it.
 * `fresh`: the drawing was just added, so closing it while still empty removes it. */
export function openDrawing(code, save, fresh) {
  const d = INK().parse(code);
  if (!d) { toast(tr('This drawing could not be read.')); return; }
  /** @type {Stroke[]} */ let strokes = d.strokes;
  const undo = [], redo = [];
  /** @type {Set<Stroke>} */ let sel = new Set();
  let tool = last.tool, color = last.c, width = last.w;
  const start = INK().serialize(d);

  const canvas = /** @type {HTMLCanvasElement} */ (h('canvas', { class: 'dcanvas', 'aria-label': tr('Drawing area') }));
  const g = /** @type {CanvasRenderingContext2D} */ (canvas.getContext('2d'));
  const stage = h('div', { class: 'dstage' }, canvas);
  let scale = 1, dpr = 1;
  /** @type {HTMLCanvasElement | null} */ let cache = null;     // the finished strokes, drawn once

  const btn = (icon, name, fn, cls) => h('button', { type: 'button', class: 'dbtn' + (cls ? ' ' + cls : ''), title: name, 'aria-label': name, onclick: fn }, icon());
  const tools = {
    pen: btn(I.pen, tr('Pen'), () => setTool('pen')),
    eraser: btn(I.eraser, tr('Eraser'), () => setTool('eraser')),
    select: btn(I.select, tr('Select'), () => setTool('select')),
  };
  const NAMES = () => ({ k: tr('Black'), b: tr('Blue'), r: tr('Red'), g: tr('Green'), o: tr('Orange') });
  const swatches = INK().COLORS.map((c) => h('button', { type: 'button', class: 'dsw ink-' + c, 'data-c': c, title: NAMES()[c], 'aria-label': NAMES()[c], onclick: () => { color = c; if (tool !== 'pen') setTool('pen'); mark(); } }, h('span', {})));
  const widths = WIDTHS.map((w, i) => h('button', { type: 'button', class: 'dwd', 'data-w': String(w), title: [tr('Thin'), tr('Medium'), tr('Thick')][i], 'aria-label': [tr('Thin'), tr('Medium'), tr('Thick')][i], onclick: () => { width = w; if (tool !== 'pen') setTool('pen'); mark(); } }, h('span', { class: 'w' + i })));
  const bUndo = btn(I.undo, tr('Undo'), () => step(undo, redo));
  const bRedo = btn(I.redo, tr('Redo'), () => step(redo, undo));
  const bText = S.inkText ? btn(I.text, tr('Convert to text'), () => convert(), 'dtext') : null;
  const bDel = btn(I.trash, tr('Delete selection'), () => { if (!sel.size) return; commit(strokes.filter((s) => !sel.has(s))); sel = new Set(); mark(); }, 'ddel');
  const done = h('button', { type: 'button', class: 'primary ddone', onclick: () => close() }, tr('Done'));
  const bar = h('div', { class: 'dbar', role: 'toolbar', 'aria-label': tr('Drawing tools') },
    // tools and actions, then colours and widths (a second row on a phone), then Done
    h('div', { class: 'dgrp dtools' }, tools.pen, tools.eraser, tools.select, h('span', { class: 'sep' }), bUndo, bRedo, bDel, bText),
    h('div', { class: 'dgrp dstyle' }, ...swatches, h('span', { class: 'sep' }), ...widths), done);
  const ov = h('div', { class: 'ov draw', role: 'dialog', 'aria-label': tr('Drawing') }, h('div', { class: 'dpanel' }, bar, stage));

  function mark() {
    for (const [k, b] of Object.entries(tools)) b.classList.toggle('on', tool === k);
    swatches.forEach((b) => b.classList.toggle('on', b.getAttribute('data-c') === color));
    widths.forEach((b) => b.classList.toggle('on', +(b.getAttribute('data-w') || 0) === width));
    bUndo.disabled = !undo.length; bRedo.disabled = !redo.length;
    bDel.hidden = !sel.size;
    if (bText) bText.disabled = !strokes.length;
    last = { tool: tool === 'select' ? 'pen' : tool, c: color, w: width };
  }
  function setTool(t) { tool = t; if (t !== 'select') sel = new Set(); mark(); paint(); }
  function commit(next) { undo.push(strokes); if (undo.length > 200) undo.shift(); redo.length = 0; strokes = next; cache = null; mark(); paint(); }
  function step(from, to) { if (!from.length) return; to.push(strokes); strokes = from.pop(); sel = new Set(); cache = null; mark(); paint(); }

  /* ---------- drawing on the screen ---------- */
  const css = getComputedStyle(document.documentElement);
  const colorOf = (c) => css.getPropertyValue('--ink-' + c).trim() || INK().HEX[c];
  function fit() {
    const r = stage.getBoundingClientRect();
    scale = Math.max(0.05, Math.min((r.width - 16) / d.w, (r.height - 16) / d.h));
    dpr = Math.min(3, window.devicePixelRatio || 1);
    canvas.style.width = Math.round(d.w * scale) + 'px'; canvas.style.height = Math.round(d.h * scale) + 'px';
    canvas.width = Math.round(d.w * scale * dpr); canvas.height = Math.round(d.h * scale * dpr);
    cache = null; paint();
  }
  function base() {
    if (cache) return cache;
    cache = document.createElement('canvas'); cache.width = canvas.width; cache.height = canvas.height;
    const c = /** @type {CanvasRenderingContext2D} */ (cache.getContext('2d'));
    c.setTransform(scale * dpr, 0, 0, scale * dpr, 0, 0);
    for (const s of strokes) if (!erased || !erased.has(s)) paintStroke(c, s, colorOf(s.c));
    return cache;
  }
  /** @type {Stroke | null} */ let live = null;
  /** @type {number[] | null} */ let box = null;       // selection being dragged: x0, y0, x1, y1
  function paint() {
    g.setTransform(1, 0, 0, 1, 0, 0); g.clearRect(0, 0, canvas.width, canvas.height);
    if (!canvas.width) return;
    g.drawImage(base(), 0, 0);
    g.setTransform(scale * dpr, 0, 0, scale * dpr, 0, 0);
    if (live) paintStroke(g, live, colorOf(live.c));
    const accent = css.getPropertyValue('--acc').trim() || '#2f5d50';
    if (sel.size) { const b = bbox([...sel]); g.setLineDash([8, 6]); g.lineWidth = 2 / scale; g.strokeStyle = accent; g.strokeRect(b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0); g.setLineDash([]); }
    if (box) { g.setLineDash([6, 6]); g.lineWidth = 1.5 / scale; g.strokeStyle = accent; g.strokeRect(Math.min(box[0], box[2]), Math.min(box[1], box[3]), Math.abs(box[2] - box[0]), Math.abs(box[3] - box[1])); g.setLineDash([]); }
  }
  const at = (e) => { const r = canvas.getBoundingClientRect(); return [Math.max(0, Math.min(d.w, (e.clientX - r.left) / scale)), Math.max(0, Math.min(d.h, (e.clientY - r.top) / scale))]; };
  let active = -1; /** @type {Set<Stroke> | null} */ let erased = null; let prev = null;
  canvas.addEventListener('pointerdown', (e) => {
    if (e.pointerType === 'pen') penSeen = true;
    if (active !== -1 || (e.pointerType === 'touch' && penSeen) || e.button > 0) return;     // one line at a time; a resting palm draws nothing
    e.preventDefault(); active = e.pointerId; canvas.setPointerCapture(e.pointerId);
    const [x, y] = at(e); prev = [x, y];
    if (tool === 'pen') {
      const p = e.pointerType === 'pen' && e.pressure > 0;
      live = { c: color, w: width, p, pts: [p ? [x, y, Math.round(e.pressure * 100)] : [x, y]] };
    } else if (tool === 'eraser') { erased = new Set(); erase(x, y); }
    else { box = [x, y, x, y]; }
    paint();
  });
  function erase(x, y) {
    let more = false;
    for (const s of strokes) if (!erased.has(s) && hits(s, x, y, 10 + width)) { erased.add(s); more = true; }
    if (more) cache = null;
  }
  canvas.addEventListener('pointermove', (e) => {
    if (e.pointerId !== active) return;
    const evs = typeof e.getCoalescedEvents === 'function' ? e.getCoalescedEvents() : [];
    for (const ev of evs.length ? evs : [e]) {
      const [x, y] = at(ev);
      if (tool === 'pen' && live) {
        const lp = live.pts[live.pts.length - 1];
        if (Math.hypot(x - lp[0], y - lp[1]) < 1.5) continue;
        if (live.pts.length >= 10000) break;
        live.pts.push(live.p ? [x, y, Math.round((ev.pressure || 0.5) * 100)] : [x, y]);
      } else if (tool === 'eraser') {
        const steps = Math.ceil(Math.hypot(x - prev[0], y - prev[1]) / 5);
        for (let k = 1; k <= steps; k++) erase(prev[0] + (x - prev[0]) * k / steps, prev[1] + (y - prev[1]) * k / steps);
      } else if (box) { box[2] = x; box[3] = y; }
      prev = [x, y];
    }
    paint();
  });
  const end = (e) => {
    if (e.pointerId !== active) return;
    active = -1;
    if (live) {
      const s = live; live = null;
      const next = [...strokes, s];
      if (INK().serialize({ ...d, strokes: next }).length > MAX_CHARS) { toast(tr('This drawing is full. Add another drawing to the note.')); paint(); }
      else commit(next);
    } else if (erased) {
      const gone = erased; erased = null;
      if (gone.size) commit(strokes.filter((s) => !gone.has(s)));
    } else if (box) {
      const x0 = Math.min(box[0], box[2]), x1 = Math.max(box[0], box[2]), y0 = Math.min(box[1], box[3]), y1 = Math.max(box[1], box[3]);
      box = null;
      sel = new Set(strokes.filter((s) => s.pts.some((p) => p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1)));
      mark(); paint();
    }
  };
  canvas.addEventListener('pointerup', end);
  canvas.addEventListener('pointercancel', (e) => { if (e.pointerId === active) { live = null; box = null; end(e); paint(); } });

  /* ---------- handwriting to text (on the device) ---------- */
  async function convert() {
    const use = sel.size ? strokes.filter((s) => sel.has(s)) : strokes;
    if (!use.length || !bText) return;
    bText.disabled = true;
    const busy = h('div', { class: 'toast', role: 'status' }, tr('Reading the handwriting on this device…'));
    showToast(busy, 30000);
    let text = '';
    try { text = String((await A('recognize_ink', { image: picture(use), lang: document.documentElement.lang || 'en' })).text || '').trim(); }
    catch (_) { busy.remove(); toast(tr('Could not read the handwriting.')); mark(); return; }
    busy.remove(); mark();
    if (!text) { toast(tr('No handwriting was recognised.')); return; }
    const ta = /** @type {HTMLTextAreaElement} */ (h('textarea', { class: 'drec', rows: String(Math.min(10, Math.max(3, text.split('\n').length + 1))), 'aria-label': tr('Recognised text') }));
    ta.value = text;
    const form = h('form', { class: 'dlg', role: 'dialog', 'aria-label': tr('Convert to text') }, h('h2', {}, tr('Convert to text')),
      h('div', { class: 'hint' }, tr('Read on this device. Check the text, then add it below the drawing. The drawing stays.')), ta,
      h('div', { class: 'btns' }, h('button', { type: 'button', onclick: () => box2.remove() }, tr('Cancel')), h('button', { type: 'submit', class: 'primary' }, tr('Add text'))));
    const box2 = h('div', { class: 'ov' }, form);
    box2.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); box2.remove(); } });
    form.addEventListener('submit', (e) => { e.preventDefault(); const t = lines(ta.value); box2.remove(); if (t) close(t); });
    document.body.append(box2);
  }

  /* ---------- closing: the block is written back ---------- */
  let closed = false;
  function close(text) {
    if (closed) return; closed = true;
    ro.disconnect();
    ov.remove();
    const now = INK().serialize({ ...d, strokes });
    if (fresh && !strokes.length && !text) save(null, '');
    else if (now !== start || text) save(now, text || '');
  }
  ov.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); close(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); if (e.shiftKey) step(redo, undo); else step(undo, redo); }
  });
  ov.addEventListener('click', (e) => e.stopPropagation());
  document.body.append(ov);
  const ro = new ResizeObserver(() => fit());          // turning the phone, iPad split view
  ro.observe(stage);
  mark(); fit();
  done.focus({ preventScroll: true });
}

/* The preview of a drawing in a note: tapped or clicked (or Enter), it opens to draw in.
 * `open(id)` is null where the note cannot be changed (preview, trash). */
export function drawingView(code, open) {
  const f = INK().view(code, tr('This drawing could not be read.'));
  const id = f.getAttribute('data-ink');
  const svg = f.querySelector('svg'); if (svg) svg.setAttribute('aria-label', tr('Drawing'));
  if (!open || !id) return f;
  f.classList.add('edit'); f.setAttribute('tabindex', '0'); f.setAttribute('role', 'button');
  f.setAttribute('aria-label', tr('Drawing. Open to draw'));
  f.addEventListener('click', (e) => { e.preventDefault(); e.stopPropagation(); open(id); });
  f.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); open(id); } });
  return f;
}
