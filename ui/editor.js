/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: the editor, toolbar, preview, saving, titles and [[links]]. */
import { attachFiles, closeLockedNote, loadAttachment, lockPanel, saveAttachment } from './attachments.js';
import { A, S, clear, h, toast } from './core.js';
import { tr } from './i18n.js';
import { dialog, itemMenu, newItem, refresh, restoreItem } from './menus.js';
import { loadTree } from './screens.js';
import { drawingView, newBlock, openDrawing } from './draw.js';
import { liveEditor } from './live.js';
import { renderTree, setNav, setSide, svgIcon } from './sidebar.js';

/* ---------- editor ---------- */
export async function openNote(id) {
  await flush();
  S.sel = id; S.note = await A('get_note', { id }); S.preview = false; setNav(false);
  renderDoc(); renderTree();
}
export function setStatus(t, ok, why) {
  const s = document.getElementById('status'); if (!s) return;
  s.textContent = t; s.className = ok ? 'ok' : ''; s.title = why || '';
}

/* Toolbar actions edit the Markdown source in the textarea (works on the selection). */
export function edit(ta, fn) {
  const s = ta.selectionStart, e = ta.selectionEnd, v = ta.value;
  const r = fn(v, s, e); ta.value = r.value; ta.focus(); ta.setSelectionRange(r.start, r.end);
  ta.dispatchEvent(new Event('input', { bubbles: true }));
}
export const wrap = (before, after, ph) => (v, s, e) => {
  const sel = v.slice(s, e) || ph;
  if (v.slice(s - before.length, s) === before && v.slice(e, e + after.length) === after && s !== e)   // toggle off
    return { value: v.slice(0, s - before.length) + sel + v.slice(e + after.length), start: s - before.length, end: e - before.length };
  return { value: v.slice(0, s) + before + sel + after + v.slice(e), start: s + before.length, end: s + before.length + sel.length };
};
export const prefixLines = (prefix, numbered) => (v, s, e) => {
  const a = v.lastIndexOf('\n', s - 1) + 1; let z = v.indexOf('\n', e); if (z < 0) z = v.length;
  const lines = v.slice(a, z).split('\n'); let n = 0;
  const has = lines.every((l) => (numbered ? /^\d+\.\s/.test(l) : l.startsWith(prefix)));
  const out = lines.map((l) => (has ? (numbered ? l.replace(/^\d+\.\s/, '') : l.slice(prefix.length)) : (numbered ? (++n) + '. ' + l : prefix + l))).join('\n');
  return { value: v.slice(0, a) + out + v.slice(z), start: a, end: a + out.length };
};
export const block = (before, after) => (v, s, e) => { const sel = v.slice(s, e) || 'code'; /* plain concatenation: "$&", "$'" in the selection stay literal */ return { value: v.slice(0, s) + before + sel + after + v.slice(e), start: s + before.length, end: s + before.length + sel.length }; };
export const insertAt = (text) => (v, s, e) => ({ value: v.slice(0, s) + text + v.slice(e), start: s + text.length, end: s + text.length });
export const link = (v, s, e) => { const sel = v.slice(s, e) || tr('link text'); const t = '[' + sel + '](https://)'; return { value: v.slice(0, s) + t + v.slice(e), start: s + sel.length + 3, end: s + sel.length + 11 }; };
/* Indent or outdent the selected lines by two spaces (lists nest this way): phones have no Tab key. */
export const indent = (out) => (v, s, e) => {
  const a = v.lastIndexOf('\n', s - 1) + 1; let z = v.indexOf('\n', e); if (z < 0) z = v.length;
  const lines = v.slice(a, z).split('\n');
  const done = lines.map((l) => (out ? l.replace(/^( {1,2}|\t)/, '') : '  ' + l)).join('\n');
  const first = out ? (lines[0].match(/^( {1,2}|\t)/) || [''])[0].length : -2;
  return { value: v.slice(0, a) + done + v.slice(z), start: Math.max(a, s - first), end: e + done.length - (z - a) };
};
/* Toolbar icons: stroke drawings built with DOM calls, or a letter set like the formatting it
 * applies (as in Apple's Notes). */
const I = {
  b: () => h('b', { class: 'ti' }, 'B'), i: () => h('i', { class: 'ti serif' }, 'I'), u: () => h('u', { class: 'ti' }, 'U'), s: () => h('s', { class: 'ti' }, 'S'),
  hi: () => svgIcon(['path', { d: 'm9 11-5 5v3h3l5-5' }], ['path', { d: 'm9 11 6-6 4 4-6 6z' }], ['path', { d: 'M13 20h7' }]),
  code: () => svgIcon(['path', { d: 'm8 8-4 4 4 4M16 8l4 4-4 4' }]),
  h1: () => h('span', { class: 'ti hx' }, 'H', h('small', {}, '1')), h2: () => h('span', { class: 'ti hx' }, 'H', h('small', {}, '2')), h3: () => h('span', { class: 'ti hx' }, 'H', h('small', {}, '3')),
  ul: () => svgIcon(['path', { d: 'M9 6h11M9 12h11M9 18h11' }], ['circle', { cx: 4.5, cy: 6, r: 1 }], ['circle', { cx: 4.5, cy: 12, r: 1 }], ['circle', { cx: 4.5, cy: 18, r: 1 }]),
  ol: () => svgIcon(['path', { d: 'M10 6h10M10 12h10M10 18h10M4 4.5h1.5V9M3.5 9h3.5M3.5 14.2a1.4 1.4 0 0 1 2.8.2c0 1.2-2.8 2-2.8 3.6h3' }]),
  task: () => svgIcon(['rect', { x: 3.5, y: 4, width: 7, height: 7, rx: 1.6 }], ['path', { d: 'm5.3 7.6 1.4 1.4 2.4-2.6M14 7.5h6.5M14 16.5h6.5' }], ['rect', { x: 3.5, y: 13, width: 7, height: 7, rx: 1.6 }]),
  quote: () => svgIcon(['path', { d: 'M5 6v12M10 8h10M10 12h10M10 16h6' }]),
  link: () => svgIcon(['path', { d: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1' }], ['path', { d: 'M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1' }]),
  wiki: () => h('span', { class: 'ti mono' }, '[[ ]]'),
  block: () => svgIcon(['rect', { x: 3, y: 4.5, width: 18, height: 15, rx: 2.5 }], ['path', { d: 'm9 10-2 2 2 2M13 14h4' }]),
  table: () => svgIcon(['rect', { x: 3, y: 4.5, width: 18, height: 15, rx: 2.5 }], ['path', { d: 'M3 9.5h18M3 14.5h18M9 4.5v15' }]),
  hr: () => svgIcon(['path', { d: 'M4 12h16' }], ['path', { d: 'M8 7h8M8 17h8', opacity: '.45' }]),
  chart: () => svgIcon(['path', { d: 'M5 20V11M12 20V5M19 20v-6M3 20h18' }]),
  flow: () => svgIcon(['rect', { x: 3.5, y: 3.5, width: 7, height: 5, rx: 1.2 }], ['rect', { x: 13.5, y: 15.5, width: 7, height: 5, rx: 1.2 }], ['path', { d: 'M7 8.5V12h10v3.5' }]),
  math: () => h('span', { class: 'ti serif' }, '∑'),
  attach: () => svgIcon(['path', { d: 'm20 11.5-8.2 8.2a5 5 0 0 1-7-7L13 4.5a3.3 3.3 0 0 1 4.7 4.7l-8.2 8.2a1.7 1.7 0 0 1-2.4-2.4L15 7.4' }]),
  indent: () => svgIcon(['path', { d: 'M11 6h9M11 12h9M11 18h9M4 8.5 7.5 12 4 15.5' }]),
  outdent: () => svgIcon(['path', { d: 'M11 6h9M11 12h9M11 18h9M7.5 8.5 4 12l3.5 3.5' }]),
  done: () => svgIcon(['path', { d: 'm6 9 6 6 6-6' }]),
  draw: () => svgIcon(['path', { d: 'M3 17c3-6 5-9 7-9 3 0-1 9 2 9 2 0 3-4 5-5' }], ['path', { d: 'm16 4 4 4-6 6h-4v-4z' }]),
};
/* [icon, name (tooltip and screen readers), action, Ctrl/Cmd key]; null = a gap between groups */
export const TOOLS = () => [
  [I.b, tr('Bold (Ctrl/Cmd+B)'), wrap('**', '**', 'bold'), 'b'], [I.i, tr('Italic (Ctrl/Cmd+I)'), wrap('*', '*', 'italic'), 'i'],
  [I.u, tr('Underline (Ctrl/Cmd+U)'), wrap('++', '++', 'underline'), 'u'], [I.s, tr('Strikethrough'), wrap('~~', '~~', 'text')],
  [I.hi, tr('Highlight'), wrap('==', '==', 'highlight')], [I.code, tr('Inline code'), wrap('`', '`', 'code')], null,
  [I.h1, tr('Heading 1'), prefixLines('# ')], [I.h2, tr('Heading 2'), prefixLines('## ')], [I.h3, tr('Heading 3'), prefixLines('### ')], null,
  [I.ul, tr('Bulleted list'), prefixLines('- ')], [I.ol, tr('Numbered list'), prefixLines('', true)], [I.task, tr('Task list'), prefixLines('- [ ] ')],
  [I.outdent, tr('Outdent'), indent(true)], [I.indent, tr('Indent'), indent(false)], [I.quote, tr('Quote'), prefixLines('> ')], null,
  [I.link, tr('Link (Ctrl/Cmd+K)'), link, 'k'], [I.wiki, tr('Link to a note'), wrap('[[', ']]', tr('Note title'))], [I.block, tr('Code block'), block('\n```\n', '\n```\n')],
  [I.table, tr('Table'), insertAt('\n| Column 1 | Column 2 |\n|---|---|\n| Cell | Cell |\n')], [I.hr, tr('Horizontal rule'), insertAt('\n\n---\n\n')], null,
  [I.chart, tr('Chart'), insertAt('\n```chart\ntype: bar\ntitle: My chart\nJan: 10\nFeb: 14\nMar: 9\n```\n')],
  [I.flow, tr('Flowchart'), insertAt('\n```flow\nStart -> Check\nCheck -> Done : yes\nCheck -> Fix : no\nFix -> Check\n```\n')],
  [I.math, tr('Math formula'), wrap('$', '$', 'x^2')]];   // a function: names follow the chosen language

/* How the preview shows what is stored in this note: images, files, #tags and [[links]]. */
export const MD_OPTS = {
  image: (id, alt) => { const img = h('img', { class: 'att', alt: alt || 'image', 'data-att': id }); loadAttachment(id).then((u) => { if (u) img.src = u; else img.replaceWith(h('span', { class: 'viz-err' }, tr('Image not found'))); }); return img; },
  attachment: (id, label) => h('button', { type: 'button', class: 'att-file', onclick: () => saveAttachment(id, label) }, '📎 ' + label),
  tag: (name) => h('button', { type: 'button', class: 'tag', onclick: () => setSide('tag', name) }, '#' + name),
  /* a drawing opens to draw in where the note can be changed (drawOpen is set by renderDoc) */
  drawing: (code) => drawingView(code, drawOpen),
  wikilink: (title, label) => h('a', { href: '#', class: 'wikilink' + (titleKnown(title) ? '' : ' missing'), title: titleKnown(title) ? tr('Open “{title}”', { title }) : tr('Create “{title}”', { title }), onclick: (e) => { e.preventDefault(); followLink(title); } }, label),
};
/** @type {((id: string) => void) | null} */ let drawOpen = null;
export function renderDoc() {
  const doc = document.getElementById('doc'); if (!doc) return; clear(doc);
  drawOpen = null;
  const t = document.getElementById('toggle'); if (t) t.textContent = S.preview ? tr('Edit') : tr('Preview');
  if (!S.note) {
    // a phone has no visible sidebar, so the empty screen offers the two ways forward itself
    doc.append(S.mobile
      ? h('div', { class: 'empty phone-empty' }, h('p', {}, tr('Select or create a note.')),
        h('button', { type: 'button', class: 'go', onclick: () => newItem('note', null) }, tr('New note')),
        h('button', { type: 'button', class: 'alt', onclick: () => setNav(true) }, tr('Show all notes')))
      : h('div', { class: 'empty' }, tr('Select or create a note.')));
    setStatus(''); return;
  }
  const n = S.note, live = S.set.live_preview;
  const sealed = n.locked && !n.open, ro = S.preview || n.trashed || sealed;
  const title = h('input', { class: 'title', value: n.title, 'aria-label': tr('Title'), placeholder: tr('Untitled'), readonly: ro ? '' : null });
  title.addEventListener('input', () => { S.note.title = title.value; queueSave(); });
  const nbar = h('div', { class: 'nbar' },
    n.archived ? h('span', { class: 'count' }, tr('Archived')) : null,
    n.locked ? h('span', { class: 'count' }, n.open ? tr('Locked note · open for now') : tr('Locked note')) : null,
    h('span', { class: 'grow' }),
    n.locked && n.open ? h('button', { type: 'button', onclick: closeLockedNote }, tr('Lock again')) : null,
    n.trashed ? null : h('button', { type: 'button', 'aria-label': tr('Note actions'), title: tr('More'), onclick: (e) => { e.stopPropagation(); itemMenu(e.clientX, e.clientY, n, 'note'); } }, '⋯'));
  const page = h('div', { class: 'page' + (live && !ro && !S.mobile ? ' wide' : '') }, nbar, title);
  if (n.trashed) page.prepend(h('div', { class: 'banner' }, tr('This note is in the trash.'), ' ', h('button', { type: 'button', onclick: () => restoreItem(n.id) }, tr('Restore'))));
  if (sealed) { page.append(lockPanel(n)); doc.append(page); setStatus(''); return; }
  const md = h('div', { class: 'md', id: 'preview', 'aria-label': tr('Preview') });
  const paint = () => {
    clear(md);
    try { md.append(window.renderMarkdown(S.note.body, MD_OPTS)); }
    catch (_) { md.append(h('p', { class: 'muted' }, tr('This note could not be previewed.'))); }   // never break the editor
  };
  const links = h('div', { class: 'blinks', 'aria-label': tr('Linked from') });
  if (!n.trashed) A('backlinks', { id: n.id }).then((bl) => {
    if (!bl.length || S.sel !== n.id) return;
    links.append(h('div', { class: 'shead' }, tr('Linked from')), ...bl.map((x) => h('a', { href: '#', onclick: (e) => { e.preventDefault(); openNote(x.id); } }, x.title || tr('Untitled'))));
  }).catch(() => {});
  if (ro) { paint(); page.append(md, links); doc.append(page); return; }        // Preview button / trash: only the formatted text

  // phones: the note stays formatted and the block being edited shows its Markdown (live
  // preview); computers: the Markdown editor with the formatted note beside it, or alone
  const inline = live && S.mobile;
  const keys = (ta) => {
    ta.addEventListener('keydown', (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const tool = TOOLS().find((x) => x && x[3] === e.key.toLowerCase());
      if (tool) { e.preventDefault(); edit(ta, tool[2]); }
    });
    ta.addEventListener('paste', (e) => {           // pasting a screenshot attaches it (metadata removed)
      const files = [...(e.clipboardData?.files || [])];
      if (files.length && !n.locked) { e.preventDefault(); attachFiles(files, ta); }
    });
  };
  let ta = null; let lp = null;
  /* Drawings: the note's text is changed where it is being edited (the phone's blocks or the
   * Markdown field), so saving and the preview follow as after typing. */
  const body = () => (lp ? lp.body() : ta.value);
  const change = (fn) => {
    if (S.note !== n) return;                             // another note is open now
    if (lp) { lp.update(fn); return; }
    const v = fn(ta.value); if (v == null) return;
    ta.value = v; ta.dispatchEvent(new Event('input', { bubbles: true })); paint();
  };
  const ink = window.CANInk;
  const drawSave = (id) => (code, text) => change((md) => ink.replace(md, id, code, text));
  drawOpen = (id) => { const code = ink.find(body(), id); if (code != null) openDrawing(code, drawSave(id), false); };
  if (inline) lp = liveEditor(n.body, (src) => window.renderMarkdown(src, MD_OPTS), (body) => { S.note.body = body; queueSave(); }, keys);
  else {
    ta = h('textarea', { class: 'ed', 'aria-label': tr('Markdown'), spellcheck: 'true', placeholder: tr('Write in Markdown…') }); ta.value = n.body;
    let timer = null;
    ta.addEventListener('input', (e) => {
      S.note.body = ta.value; queueSave();
      if (!live) return;
      clearTimeout(timer);
      const ch = e.data || '';
      if (e.inputType === 'insertLineBreak' || /[\s*_`~=+\])>#|$-]/.test(ch)) paint();   // a space, newline or closing mark renders at once
      else timer = setTimeout(paint, 250);
    });
    keys(ta);
  }
  const cur = () => (lp ? lp.current() : ta);
  const addDrawing = () => {
    const b = newBlock(); const id = (/^v1 \d+ \d+ ([0-9a-f]{8})/m.exec(b) || [])[1];
    const ta0 = cur(); const prev = body();
    // below the line the caret is on, with a blank line before and after it
    edit(ta0, (v, st) => {
      let at = v.indexOf('\n', st); if (at < 0) at = v.length;
      const before = v.slice(0, at), rest = v.slice(at);
      const sep = before === '' || before.endsWith('\n\n') ? '' : before.endsWith('\n') ? '\n' : '\n\n';
      const tail = rest === '' || !rest.startsWith('\n\n') ? '\n' : '';
      const t = sep + b + tail;
      return { value: before + t + rest, start: at + t.length, end: at + t.length };
    });
    const inserted = body();
    /** @type {HTMLElement | null} */ (document.activeElement)?.blur();      // the phone's keyboard goes away
    const save = drawSave(id);
    const code = ink.find(body(), id);
    // closed while still empty: the note goes back to what it was
    if (code != null) openDrawing(code, (c, text) => { if (c == null && !text && body() === inserted) change(() => prev); else save(c, text); }, true);
  };
  const fileIn = h('input', { type: 'file', multiple: true, hidden: true, 'aria-label': tr('Choose files to attach') });
  fileIn.addEventListener('change', () => { sheet(false); attachFiles([...fileIn.files], cur); fileIn.value = ''; });
  fileIn.addEventListener('cancel', () => sheet(false));
  const btn = (icon, name, fn) => h('button', { type: 'button', title: name, 'aria-label': name, onmousedown: (e) => e.preventDefault(), onclick: fn }, icon());
  // phones: drawing comes first on the bar, as with Apple's Notes
  const drawBtn = btn(I.draw, tr('Add a drawing'), addDrawing);
  // phones: the buttons scroll sideways and Done stays at the end, like a keyboard's bar
  if (S.set.toolbar) page.append(h('div', { class: 'tbar', role: 'toolbar', 'aria-label': tr('Formatting') },
    h('div', { class: 'tscroll' }, S.mobile ? drawBtn : null, S.mobile ? h('span', { class: 'sep' }) : null, ...TOOLS().map((x) => (x ? btn(x[0], x[1], () => edit(cur(), x[2])) : h('span', { class: 'sep' }))),
      h('span', { class: 'sep' }), S.mobile ? null : drawBtn,
      n.locked ? null : btn(I.attach, tr('Attach an image or file (photo location data is removed)'), () => { sheet(true); fileIn.click(); }), fileIn),
    S.mobile ? Object.assign(btn(I.done, tr('Done'), () => { /** @type {HTMLElement | null} */ (document.activeElement)?.blur(); }), { className: 'done' }) : null));
  if (lp) page.append(lp.el);
  else if (live) { paint(); page.append(h('div', { class: 'split' }, ta, md)); } else page.append(ta);
  page.append(links);
  doc.append(page);
  if (ta) setTimeout(() => ta.focus(), 0);
}
/* Phones: a file picker the app opens is not "leaving the app" (see Lock when leaving the app). */
export function sheet(open) { if (S.mobile) A('system_sheet', { open }).catch(() => {}); }
export function togglePreview() { S.preview = !S.preview; renderDoc(); }
export function queueSave() { S.dirty = true; S.lastEdit = Date.now(); setStatus(tr('Editing…')); clearTimeout(S.timer); S.timer = setTimeout(flush, 700); }
export async function flush() {
  clearTimeout(S.timer); if (!S.dirty || !S.note) return; S.dirty = false;
  const { id, title, body } = S.note;
  if (S.note.trashed || (S.note.locked && !S.note.open)) return;
  try { await A('update_note', { id, title, body }); setStatus(tr('Saved · encrypted'), true); await loadTree(); renderTree(); }
  catch (e) { S.dirty = true; if (e.code !== 'locked') setStatus(tr('Could not save')); }
}

/* ---------- titles, [[links]] ---------- */
export function allEntries() {
  const out = []; const walk = (n) => { for (const x of n.notes || []) out.push(x); for (const f of n.folders || []) walk(f); };
  if (S.tree) walk(S.tree); return out;
}
export const tkey = (t) => String(t).trim().normalize('NFKC').toLowerCase();
export function titleKnown(t) { const k = tkey(t); return allEntries().some((x) => tkey(x.title) === k); }
export async function followLink(title) {
  await flush();
  try {
    const r = await A('resolve_link', { title });
    if (r.id) return openNote(r.id);
    const ok = await dialog(tr('Create “{title}”?', { title }), [], tr('Create note'), h('div', { class: 'hint' }, tr('No note has this title yet.')));
    if (!ok) return;
    const c = await A('create_note', { title, parent: S.note ? S.note.parent : null }); await refresh(); await openNote(c.id);
  } catch (e) { toast(e.message); }
}
