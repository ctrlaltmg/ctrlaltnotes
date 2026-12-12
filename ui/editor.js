/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: the editor, toolbar, preview, saving, titles and [[links]]. */
import { attachFiles, closeLockedNote, loadAttachment, lockPanel, saveAttachment } from './attachments.js';
import { A, S, clear, h, toast } from './core.js';
import { tr } from './i18n.js';
import { dialog, itemMenu, refresh, restoreItem } from './menus.js';
import { loadTree } from './screens.js';
import { renderTree, setNav, setSide } from './sidebar.js';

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
export const TOOLS = () => [
  ['B', tr('Bold (Ctrl/Cmd+B)'), wrap('**', '**', 'bold'), 'b'], ['I', tr('Italic (Ctrl/Cmd+I)'), wrap('*', '*', 'italic'), 'i'],
  ['U', tr('Underline (Ctrl/Cmd+U)'), wrap('++', '++', 'underline'), 'u'], ['S', tr('Strikethrough'), wrap('~~', '~~', 'text')],
  ['Hi', tr('Highlight'), wrap('==', '==', 'highlight')], ['</>', tr('Inline code'), wrap('`', '`', 'code')], null,
  ['H1', tr('Heading 1'), prefixLines('# ')], ['H2', tr('Heading 2'), prefixLines('## ')], ['H3', tr('Heading 3'), prefixLines('### ')], null,
  [tr('• List'), tr('Bulleted list'), prefixLines('- ')], [tr('1. List'), tr('Numbered list'), prefixLines('', true)], [tr('☑ Task'), tr('Task list'), prefixLines('- [ ] ')], ['❝', tr('Quote'), prefixLines('> ')], null,
  [tr('Link'), tr('Link (Ctrl/Cmd+K)'), link, 'k'], ['[[ ]]', tr('Link to a note'), wrap('[[', ']]', tr('Note title'))], [tr('Code block'), tr('Code block'), block('\n```\n', '\n```\n')],
  [tr('Table'), tr('Table'), insertAt('\n| Column 1 | Column 2 |\n|---|---|\n| Cell | Cell |\n')], ['―', tr('Horizontal rule'), insertAt('\n\n---\n\n')], null,
  [tr('Chart'), tr('Chart'), insertAt('\n```chart\ntype: bar\ntitle: My chart\nJan: 10\nFeb: 14\nMar: 9\n```\n')],
  [tr('Flow'), tr('Flowchart'), insertAt('\n```flow\nStart -> Check\nCheck -> Done : yes\nCheck -> Fix : no\nFix -> Check\n```\n')],
  ['∑', tr('Math formula'), wrap('$', '$', 'x^2')]];   // a function: labels follow the chosen language

/* How the preview shows what is stored in this note: images, files, #tags and [[links]]. */
export const MD_OPTS = {
  image: (id, alt) => { const img = h('img', { class: 'att', alt: alt || 'image', 'data-att': id }); loadAttachment(id).then((u) => { if (u) img.src = u; else img.replaceWith(h('span', { class: 'viz-err' }, tr('Image not found'))); }); return img; },
  attachment: (id, label) => h('button', { type: 'button', class: 'att-file', onclick: () => saveAttachment(id, label) }, '📎 ' + label),
  tag: (name) => h('button', { type: 'button', class: 'tag', onclick: () => setSide('tag', name) }, '#' + name),
  wikilink: (title, label) => h('a', { href: '#', class: 'wikilink' + (titleKnown(title) ? '' : ' missing'), title: titleKnown(title) ? tr('Open “{title}”', { title }) : tr('Create “{title}”', { title }), onclick: (e) => { e.preventDefault(); followLink(title); } }, label),
};
export function renderDoc() {
  const doc = document.getElementById('doc'); if (!doc) return; clear(doc);
  const t = document.getElementById('toggle'); if (t) t.textContent = S.preview ? tr('Edit') : tr('Preview');
  if (!S.note) { doc.append(h('div', { class: 'empty' }, tr('Select or create a note.'))); setStatus(''); return; }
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
  const page = h('div', { class: 'page' + (live && !ro ? ' wide' : '') }, nbar, title);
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

  const ta = h('textarea', { class: 'ed', 'aria-label': tr('Markdown'), spellcheck: 'true', placeholder: tr('Write in Markdown…') }); ta.value = n.body;
  let timer = null;
  ta.addEventListener('input', (e) => {
    S.note.body = ta.value; queueSave();
    if (!live) return;
    clearTimeout(timer);
    const ch = e.data || '';
    if (e.inputType === 'insertLineBreak' || /[\s*_`~=+\])>#|$-]/.test(ch)) paint();   // a space, newline or closing mark renders at once
    else timer = setTimeout(paint, 250);
  });
  ta.addEventListener('keydown', (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    const tool = TOOLS().find((x) => x && x[3] === e.key.toLowerCase());
    if (tool) { e.preventDefault(); edit(ta, tool[2]); }
  });
  ta.addEventListener('paste', (e) => {           // pasting a screenshot attaches it (metadata removed)
    const files = [...(e.clipboardData?.files || [])];
    if (files.length && !n.locked) { e.preventDefault(); attachFiles(files, ta); }
  });
  const fileIn = h('input', { type: 'file', multiple: true, hidden: true, 'aria-label': tr('Choose files to attach') });
  fileIn.addEventListener('change', () => { attachFiles([...fileIn.files], ta); fileIn.value = ''; });
  if (S.set.toolbar) page.append(h('div', { class: 'tbar', role: 'toolbar', 'aria-label': tr('Formatting') }, ...TOOLS().map((x) => (x ? h('button', { type: 'button', title: x[1], 'aria-label': x[1], onmousedown: (e) => e.preventDefault(), onclick: () => edit(ta, x[2]) }, x[0]) : h('span', { class: 'sep' }))),
    n.locked ? null : h('span', { class: 'sep' }), n.locked ? null : h('button', { type: 'button', title: tr('Attach an image or file (photo location data is removed)'), 'aria-label': tr('Attach file'), onmousedown: (e) => e.preventDefault(), onclick: () => fileIn.click() }, '📎'), fileIn));
  if (live) { paint(); page.append(h('div', { class: 'split' }, ta, md)); } else page.append(ta);
  page.append(links);
  S.activeTa = ta; doc.append(page); setTimeout(() => ta.focus(), 0);
}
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
