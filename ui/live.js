/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: the live editor for phones, in the manner of Obsidian's live preview. The note
 * is shown formatted; tapping a paragraph, list, table or code block turns only that block back
 * into its Markdown, with the caret where the finger was. Everything else stays formatted, and
 * the block is formatted again as soon as the caret leaves it. The text itself is never rebuilt:
 * the note is cut into blocks at blank lines and joined back exactly as it was. */
import { clear, h } from './core.js';
import { tr } from './i18n.js';

/* ---------- blocks: cut at blank lines outside fenced code, kept line for line ---------- */
/** @typedef {{ lines: string[], gap: string[] }} Block  a block's lines and the blank lines after it */
/** @param {string} src @returns {{ lead: string[], blocks: Block[] }} */
export function splitBlocks(src) {
  const out = { lead: /** @type {string[]} */ ([]), blocks: /** @type {Block[]} */ ([]) };
  let cur = null; let fence = null;
  for (const line of String(src).split('\n')) {
    if (fence === null && /^\s*$/.test(line)) { (cur ? cur.gap : out.lead).push(line); continue; }
    if (cur && cur.gap.length) cur = null;
    if (!cur) { cur = { lines: [], gap: [] }; out.blocks.push(cur); }
    cur.lines.push(line);
    const m = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (m && fence === null) fence = m[1];
    else if (m && m[1][0] === fence[0] && m[1].length >= fence.length && /^ {0,3}[`~]+\s*$/.test(line)) fence = null;
  }
  return out;
}
/** @param {{ lead: string[], blocks: Block[] }} d */
export function joinBlocks(d) {
  const all = [...d.lead]; for (const b of d.blocks) all.push(...b.lines, ...b.gap);
  return all.join('\n');
}

/* Where in a block's Markdown a tap at (x, y) on its formatted text belongs: the last few
 * characters before the tap are looked up in the source, nearest to the same proportion of
 * the way through. null = not known (the caret goes to the end). */
function caretOffset(el, src, x, y) {
  /** @type {Range | null} */ let r = null;
  const d = /** @type {any} */ (document);
  if (d.caretRangeFromPoint) r = d.caretRangeFromPoint(x, y);
  else if (d.caretPositionFromPoint) { const p = d.caretPositionFromPoint(x, y); if (p) { r = document.createRange(); r.setStart(p.offsetNode, p.offset); } }
  if (!r || !el.contains(r.startContainer)) return null;
  const pre = document.createRange(); pre.selectNodeContents(el); pre.setEnd(r.startContainer, r.startOffset);
  const seen = pre.toString(); if (!seen.trim()) return 0;
  const where = src.length * (seen.length / Math.max(1, (el.textContent || '').length));
  for (const n of [24, 16, 10, 6, 3]) {
    if (seen.length < n) continue;
    const tail = seen.slice(-n); let best = -1;
    for (let k = src.indexOf(tail); k >= 0; k = src.indexOf(tail, k + 1)) if (best < 0 || Math.abs(k + n - where) < Math.abs(best + n - where)) best = k;
    if (best >= 0) return best + n;
  }
  return null;
}

const TASK = /^(\s*(?:[-*+]|\d{1,9}[.)])\s+\[)([ xX])(\])/;

/* The editor. `render(markdown)` formats one block; `changed(body)` is told the whole note after
 * every edit; `setup(textarea)` adds keyboard shortcuts and pasting to each block being edited.
 * Returns the element and `current()`, the textarea being edited (the end of the note is opened
 * for editing if none is), for the formatting toolbar. */
export function liveEditor(body, render, changed, setup) {
  let doc = splitBlocks(body);
  /** @type {{ i: number, ta: HTMLTextAreaElement, was: string[] } | null} */ let editing = null;
  /** @type {{ j: number, off: number | null, t: number } | null} */ let tap = null;
  let caret = -1;                 // where the caret was in the whole note when editing last stopped
  const box = h('div', { class: 'md lp', id: 'preview' });
  // an empty note says where to start (the space after the last block is tapped to write)
  const tail = h('div', { class: 'lptail', 'aria-hidden': 'true', 'data-hint': tr('Write in Markdown…') });
  const text = (i) => doc.blocks[i].lines.join('\n');
  const grow = (ta) => { ta.style.height = 'auto'; ta.style.height = ta.scrollHeight + 'px'; };

  const view = (i) => {
    const el = h('div', { class: 'lpb', tabindex: '0' });
    try { el.append(render(text(i))); } catch (_) { /* shown as its source below */ }
    // nothing visible (a footnote's text, a lone reference): show the Markdown, so it can be tapped
    if (!(el.textContent || '').trim() && !el.querySelector('img,svg,hr,math,table,input,button')) { clear(el); el.append(h('div', { class: 'lpsrc' }, text(i))); }
    el.querySelectorAll('li.task input').forEach((cb) => { /** @type {HTMLInputElement} */ (cb).disabled = false; });
    el.addEventListener('keydown', (e) => { if ((e.key === 'Enter' || e.key === ' ') && e.target === el) { e.preventDefault(); edit([...box.children].indexOf(el), null); } });
    return el;
  };
  const paint = () => { clear(box); doc.blocks.forEach((_, i) => box.append(view(i))); box.append(tail); };

  function edit(i, off) {
    i = finish(i);
    if (i < 0 || i >= doc.blocks.length) return;
    const ta = /** @type {HTMLTextAreaElement} */ (h('textarea', { class: 'lped', rows: '1', 'aria-label': tr('Markdown'), spellcheck: 'true', placeholder: tr('Write in Markdown…') }));
    ta.value = text(i);
    if (/^ {0,3}(`{3,}|~{3,})|^ {4}/.test(ta.value)) ta.classList.add('code');      // code is edited in a code font
    editing = { i, ta, was: doc.blocks.map((b) => b.lines.join('\n')) };
    box.children[i].replaceWith(ta); grow(ta);
    ta.addEventListener('input', () => { if (!editing || editing.ta !== ta) return; doc.blocks[editing.i].lines = ta.value.split('\n'); grow(ta); changed(joinBlocks(doc)); });
    ta.addEventListener('blur', () => { if (editing && editing.ta === ta) finish(); });
    setup(ta);
    const p = off == null ? ta.value.length : Math.min(off, ta.value.length);
    ta.focus({ preventScroll: true }); ta.setSelectionRange(p, p);
  }
  /* The block being edited is formatted again; it may now be several blocks, or none. Only the
   * blocks that changed are drawn again, so a tap on another block still finds it. Returns
   * where block `track` is now (-1: it was part of the change). */
  function finish(track = -1) {
    if (!editing) return track;
    const { i, ta, was } = editing; editing = null;
    doc.blocks[i].lines = ta.value.split('\n');
    caret = startOf(i) + ta.selectionEnd;
    doc = splitBlocks(joinBlocks(doc));
    const now = doc.blocks.map((b) => b.lines.join('\n'));
    let p = 0; while (p < i && p < now.length && was[p] === now[p]) p++;
    let q = 0; while (q < was.length - 1 - i && q < now.length - p && was[was.length - 1 - q] === now[now.length - 1 - q]) q++;
    const anchor = box.children[was.length - q];
    [...box.children].slice(p, was.length - q).forEach((k) => k.remove());
    for (let j = p; j < now.length - q; j++) box.insertBefore(view(j), anchor);
    const moved = (j) => (j >= was.length - q ? j + now.length - was.length : j >= p ? -1 : j);
    if (tap) { tap.j = moved(tap.j); if (tap.j < 0) tap = null; }
    return track < 0 ? track : moved(track);
  }
  /* Where block i starts in the whole note, and which block holds a position in it. */
  function startOf(i) {
    let n = doc.lead.reduce((a, l) => a + l.length + 1, 0);
    for (let k = 0; k < i; k++) for (const l of [...doc.blocks[k].lines, ...doc.blocks[k].gap]) n += l.length + 1;
    return n;
  }
  function blockAt(pos) {
    for (let k = doc.blocks.length - 1; k >= 0; k--) { const a = startOf(k); if (pos >= a) return { j: k, off: Math.min(pos - a, text(k).length) }; }
    return null;
  }
  function editEnd() {
    // already writing at the end (a new note's empty block): keep it, and focus it again; the
    // tap is what makes iOS show the keyboard
    if (editing && editing.i === doc.blocks.length - 1) {
      const { ta } = editing; ta.focus({ preventScroll: true }); ta.setSelectionRange(ta.value.length, ta.value.length); return;
    }
    if (!doc.blocks.length) {          // an empty note: one empty block, the blank lines after it
      doc = { lead: [], blocks: [{ lines: [''], gap: doc.lead.slice(1) }] };
      box.insertBefore(view(0), tail);
    }
    edit(doc.blocks.length - 1, null);
  }
  function toggleTask(j, k) {
    const b = doc.blocks[j]; let n = -1;
    const at = b.lines.findIndex((l) => TASK.test(l) && ++n === k); if (at < 0) return;
    b.lines[at] = b.lines[at].replace(TASK, (_, a, x, z) => a + (x === ' ' ? 'x' : ' ') + z);
    changed(joinBlocks(doc)); box.children[j].replaceWith(view(j));
  }

  // where a tap starts decides what it edits: the layout may move when the block being edited
  // is formatted again, before the click arrives
  box.addEventListener('pointerdown', (e) => {
    tap = null;
    const t = /** @type {Element} */ (e.target);
    const el = t.closest('.lpb');
    if (!el || t.closest('a,button,input,label,summary,audio,video,figure.ink.edit')) return;   // a drawing opens to draw in
    const j = [...box.children].indexOf(el);
    tap = { j, off: caretOffset(el, text(j), e.clientX, e.clientY), t: Date.now() };
  });
  box.addEventListener('pointercancel', () => { tap = null; });     // a scroll, not a tap
  box.addEventListener('click', (e) => {
    const t = /** @type {Element} */ (e.target);
    const cb = t.closest('li.task input');
    if (cb) {                                                        // tick a task in place
      e.preventDefault(); tap = null;
      const el = cb.closest('.lpb'); const j = [...box.children].indexOf(/** @type {Element} */ (el));
      if (j >= 0) toggleTask(j, [...(el?.querySelectorAll('li.task input') || [])].indexOf(cb));
      return;
    }
    if (t === tail) { tap = null; editEnd(); return; }
  });
  // the click itself may land elsewhere once the layout moved: act on the tap, wherever it lands
  const onClick = () => {
    if (!box.isConnected) { document.removeEventListener('click', onClick, true); return; }
    const x = tap; tap = null;
    // at once, inside the tap: iOS shows the keyboard only for a field focused by the user's tap
    if (x && Date.now() - x.t < 1500 && !(editing && editing.i === x.j)) edit(x.j, x.off);
  };
  document.addEventListener('click', onClick, true);

  paint();
  return {
    el: box,
    /** The whole note as it stands (the block being edited included). */
    body: () => { if (editing) doc.blocks[editing.i].lines = editing.ta.value.split('\n'); return joinBlocks(doc); },
    /** Change the whole note's text (a drawing drawn, text added): `fn(body)` gives the new one,
     * or null for no change. The block being edited is closed first. */
    update: (fn) => {
      finish();
      const v = fn(joinBlocks(doc)); if (v == null) return;
      doc = splitBlocks(v); caret = -1; tap = null; paint(); changed(v);
    },
    // the toolbar: the block being edited, or the one where editing last stopped (a picker or
    // the keyboard's Done button ended it), or the end of the note
    current: () => {
      if (!editing) { const at = caret >= 0 ? blockAt(caret) : null; if (at) edit(at.j, at.off); else editEnd(); }
      return /** @type {{ ta: HTMLTextAreaElement }} */ (editing).ta; },
  };
}
