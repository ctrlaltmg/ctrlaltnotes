/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: the sidebar: tree, tags, archive, trash, drag and drop. */
import { $app, A, S, clear, h, toast } from './core.js';
import { openNote, renderDoc, togglePreview } from './editor.js';
import { openGraph, openToday } from './extras.js';
import { tr } from './i18n.js';
import { lockNow } from './main.js';
import { deleteForever, emptyTrash, itemMenu, menu, newItem, refresh, restoreItem } from './menus.js';
import { openSettings } from './settings.js';

/* ---------- sidebar state, icons, drag and drop helpers ---------- */
export const SVGNS = 'http://www.w3.org/2000/svg';
export function svgIcon(...shapes) {                  // tiny stroke icons built with DOM calls (no HTML strings)
  const svg = document.createElementNS(SVGNS, 'svg');
  for (const [k, v] of Object.entries({ viewBox: '0 0 24 24', width: '18', height: '18', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.8', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' })) svg.setAttribute(k, v);
  for (const [tag, attrs] of shapes) { const e = document.createElementNS(SVGNS, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); svg.append(e); }
  return svg;
}
export const ICON_SIDEBAR = () => svgIcon(['rect', { x: 3, y: 4, width: 18, height: 16, rx: 2.5 }], ['line', { x1: 9, y1: 4, x2: 9, y2: 20 }]);
export const ICON_PIN = () => svgIcon(['path', { d: 'M9 4h6l-1 6 3 3H7l3-3z' }], ['line', { x1: 12, y1: 13, x2: 12, y2: 20 }]);
export const ICON_LOCK = () => svgIcon(['rect', { x: 5, y: 11, width: 14, height: 9, rx: 2 }], ['path', { d: 'M8 11V8a4 4 0 0 1 8 0v3' }]);
export const SIDE_MIN = 280;
export const sideMax = () => Math.max(SIDE_MIN, Math.floor(window.innerWidth / 4));       // at most 1/4 of the window (never below the start width)
export const clampSide = (w) => Math.min(sideMax(), Math.max(SIDE_MIN, Math.round(w)));
try { const v = JSON.parse(localStorage.getItem('can.side') || '{}'); S.sideW = Number(v.w) || SIDE_MIN; S.sideOpen = v.open !== false; } catch (_) { S.sideW = SIDE_MIN; S.sideOpen = true; }
export function saveSide() { try { localStorage.setItem('can.side', JSON.stringify({ w: S.sideW, open: S.sideOpen })); } catch (_) { /* optional convenience */ } }
export function applySide() {
  const shell = /** @type {HTMLElement | null} */ (document.querySelector('.shell')); if (!shell) return;
  S.sideW = clampSide(S.sideW);
  shell.style.setProperty('--sw', S.sideW + 'px');
  shell.classList.toggle('collapsed', !S.sideOpen);
  const t = document.getElementById('side-toggle');
  if (t) { const label = S.sideOpen ? tr('Hide sidebar') : tr('Show sidebar'); t.title = tr('{action} (Ctrl/Cmd+B)', { action: label }); t.setAttribute('aria-label', label); t.setAttribute('aria-expanded', String(S.sideOpen)); }
}
export function toggleSide() { S.sideOpen = !S.sideOpen; applySide(); saveSide(); }
window.addEventListener('resize', applySide);
/* Unfolding a foldable (or widening a window) past the phone layout: the drawer and its scrim
   are phone-only, so close them rather than leave a dimmed screen behind. */
window.matchMedia('(max-width: 720px)').addEventListener('change', (e) => { if (!e.matches && S.nav) setNav(false); });
export function startResize(e) {
  e.preventDefault(); const x0 = e.clientX, w0 = S.sideW; const bar = e.currentTarget; bar.setPointerCapture?.(e.pointerId);
  document.body.classList.add('resizing');
  const move = (ev) => { S.sideW = clampSide(w0 + ev.clientX - x0); applySide(); };
  const up = () => { bar.removeEventListener('pointermove', move); bar.removeEventListener('pointerup', up); bar.removeEventListener('pointercancel', up); document.body.classList.remove('resizing'); saveSide(); };
  bar.addEventListener('pointermove', move); bar.addEventListener('pointerup', up); bar.addEventListener('pointercancel', up);
}
/* where is an item in the tree? -> { item, parent (id or null), kind } */
export function locate(node, id, parent) {
  for (const f of node.folders || []) { if (f.id === id) return { item: f, parent, kind: 'folder' }; const r = locate(f, id, f.id); if (r) return r; }
  for (const n of node.notes || []) if (n.id === id) return { item: n, parent, kind: 'note' };
  return null;
}
export function insideFolder(folder, id) { return (folder.folders || []).some((f) => f.id === id || insideFolder(f, id)); }
/* can the dragged item be dropped on this folder (id) or on the top level (null)? */
export function canDrop(target) {
  const d = S.drag; if (!d) return false;
  const here = locate(S.tree, d.id, null); if (!here) return false;
  if (here.parent === target) return false;                              // already there
  if (here.kind === 'folder' && target) { if (target === d.id) return false; if (insideFolder(here.item, target)) return false; }
  return true;
}
export async function doMove(target) {
  const d = S.drag; S.drag = null; if (!d) return;
  try { await A('move_item', { id: d.id, parent: target }); if (target) S.open.add(target); await refresh(); }
  catch (e) { toast(e.message || tr('Could not move it.')); }
}
export const dragRow = (row, id, kind) => {
  row.draggable = true;
  row.addEventListener('dragstart', (e) => { S.drag = { id, kind }; e.dataTransfer.effectAllowed = 'move'; try { e.dataTransfer.setData('text/plain', id); } catch (_) { /* ok */ } row.classList.add('dragging'); });
  row.addEventListener('dragend', () => { S.drag = null; document.querySelectorAll('.dragging,.drop,.droproot').forEach((x) => x.classList.remove('dragging', 'drop', 'droproot')); });
};

/* What the sidebar offers to create (right-click its background, long-press it, or "New"). */
export function newMenu(x, y) { menu(x, y, [[tr('New note'), () => newItem('note', null)], [tr('New folder'), () => newItem('folder', null)]]); }
/* Open or close the sidebar drawer (phones). */
export function setNav(open, btn) {
  S.nav = open; document.querySelector('.shell')?.classList.toggle('nav', open);
  (btn || document.querySelector('.menu-btn'))?.setAttribute('aria-expanded', open ? 'true' : 'false');
}
/* Phones: swipe right to open the sidebar and left to close it. The drawer follows the finger
 * and settles with the same spring as everything else; a quick flick is enough. Sideways
 * scrolling (tables, code, the formatting bar), dialogs and text selection keep their gestures. */
let swipe = null;
function sideways(el) {
  for (let e = el; e && e !== document.body; e = e.parentElement) if (e.scrollWidth > e.clientWidth + 1 && /(auto|scroll)/.test(getComputedStyle(e).overflowX)) return true;
  return false;
}
document.addEventListener('touchstart', (e) => {
  swipe = null;
  const t = /** @type {Element} */ (e.target);
  if (S.view !== 'main' || e.touches.length !== 1 || !window.matchMedia('(max-width:720px)').matches) return;
  if (document.querySelector('.ov,.menu') || sideways(t) || t.closest('.resizer')) return;
  const f = /** @type {HTMLTextAreaElement} */ (t.closest('textarea,input'));
  if (f && f.selectionStart !== f.selectionEnd) return;                 // adjusting a selection
  const shell = document.querySelector('.shell'); const aside = shell?.querySelector('aside'); if (!shell || !aside) return;
  const p = e.touches[0];
  swipe = { x0: p.clientX, y0: p.clientY, x: p.clientX, t: e.timeStamp, v: 0, open: !!S.nav, drag: null, shell, aside, scrim: /** @type {HTMLElement} */ (shell.querySelector('.scrim')), w: aside.getBoundingClientRect().width || 300 };
}, { passive: true });
document.addEventListener('touchmove', (e) => {
  const g = swipe; if (!g) return;
  const p = e.touches[0]; const dx = p.clientX - g.x0, dy = p.clientY - g.y0;
  if (g.drag === null) {
    if (Math.abs(dx) < 10 && Math.abs(dy) < 10) return;
    g.drag = Math.abs(dx) > Math.abs(dy) * 1.3 && (g.open ? dx < 0 : dx > 0);
    if (!g.drag) { swipe = null; return; }
    g.shell.classList.add('dragging');
  }
  e.preventDefault();
  const off = g.open ? Math.min(0, dx) : Math.min(0, dx - g.w);           // -width (closed) .. 0 (open)
  g.aside.style.transform = 'translateX(' + off + 'px)';
  if (g.scrim) g.scrim.style.opacity = String(Math.max(0, 1 + off / g.w));
  g.v = (p.clientX - g.x) / Math.max(1, e.timeStamp - g.t); g.x = p.clientX; g.t = e.timeStamp;
}, { passive: false });
const endSwipe = () => {
  const g = swipe; swipe = null; if (!g || !g.drag) return;
  const dx = g.x - g.x0; const shown = g.open ? 1 + Math.min(0, dx) / g.w : Math.max(0, dx) / g.w;
  const open = g.v > 0.4 ? true : g.v < -0.4 ? false : shown > 0.5;
  g.shell.classList.remove('dragging'); g.aside.style.transform = ''; if (g.scrim) g.scrim.style.opacity = '';
  setNav(open); if (open) swipeLearned();
};
document.addEventListener('touchend', endSwipe); document.addEventListener('touchcancel', endSwipe);

export function draw() {
  clear($app);
  const q = h('input', { class: 'search', type: 'search', placeholder: tr('Search'), 'aria-label': tr('Search'), value: S.q });
  q.addEventListener('input', async () => { S.q = q.value; await renderTree(); q.focus(); });
  const treeBox = h('div', { class: 'tree', id: 'tree', role: 'tree' });
  treeBox.addEventListener('dragover', (e) => {            // dropping on the empty part of the list = top level
    if (!S.drag || !canDrop(null)) return; e.preventDefault(); e.dataTransfer.dropEffect = 'move'; treeBox.classList.add('droproot');
  });
  treeBox.addEventListener('dragleave', (e) => { if (!treeBox.contains(e.relatedTarget)) treeBox.classList.remove('droproot'); });
  treeBox.addEventListener('drop', (e) => { if (!S.drag || !canDrop(null)) return; e.preventDefault(); treeBox.classList.remove('droproot'); doMove(null); });
  const nb = (label, title, fn) => h('button', { type: 'button', title, onclick: fn }, label);   // the visible word is the accessible name
  const navs = h('div', { class: 'navs', role: 'toolbar', 'aria-label': tr('Views') },
    S.set.daily_note === false ? null : nb(tr('Today'), tr('Today’s daily note'), openToday), nb(tr('Graph'), tr('Graph of linked notes'), openGraph),
    nb(tr('Tags'), tr('Browse tags'), () => setSide('tags')), nb(tr('Archive|the view'), tr('Archived notes'), () => setSide('archive')), nb(tr('Trash'), tr('Trash'), () => setSide('trash')));
  const side = h('aside', {},
    h('div', { class: 'sidelogo', role: 'img', 'aria-label': 'CtrlAltNotes' }, h('img', { class: 'logo-l', src: 'logo.svg', alt: '' }), h('img', { class: 'logo-d', src: 'logo-dark.svg', alt: '' }), h('img', { class: 'sidemark', src: 'icon.svg', alt: '' })),
    q, navs, treeBox,
    h('div', { class: 'sfoot' },
      h('button', { id: 'side-toggle', class: 'icon', onclick: toggleSide }, ICON_SIDEBAR()),
      h('button', { class: 'newbtn', type: 'button', onclick: (e) => { e.stopPropagation(); const r = /** @type {Element} */ (e.currentTarget).getBoundingClientRect(); newMenu(r.left, r.top - 76); } }, tr('New')),
      h('button', { class: 'lockbtn', onclick: lockNow, title: tr('Ctrl/Cmd+L') }, tr('Lock')),
      h('button', { class: 'lockmini icon', onclick: lockNow, 'aria-label': tr('Lock'), title: tr('Lock (Ctrl/Cmd+L)') }, ICON_LOCK()),
      h('span', { class: 'sfoot-sp' })),
    h('div', { class: 'resizer', role: 'separator', 'aria-orientation': 'vertical', 'aria-label': tr('Resize sidebar'), tabindex: '0',
      onpointerdown: startResize,
      onkeydown: (e) => { if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); S.sideW = clampSide(S.sideW + (e.key === 'ArrowRight' ? 16 : -16)); applySide(); saveSide(); } } }));
  side.addEventListener('contextmenu', (e) => {              // right-click the sidebar background: create things
    if (e.defaultPrevented || e.target.closest('input,.row,button,.resizer')) return;
    e.preventDefault(); newMenu(e.clientX, e.clientY);
  });
  // tapping a failure shows why (phones have no hover for the title)
  const status = h('span', { id: 'status', onclick: () => { if (status.title) toast(status.title); } }, '');
  const top = h('div', { class: 'top' },
    h('button', { class: 'menu-btn', 'aria-label': tr('Toggle navigation'), 'aria-expanded': S.nav ? 'true' : 'false', onclick: (e) => setNav(!S.nav, /** @type {Element} */ (e.currentTarget)) }, tr('Menu')),
    status, h('span', { class: 'grow' }),
    // phones with live preview: the note is always formatted, so there is nothing to switch
    S.mobile && S.set.live_preview ? null : h('button', { id: 'toggle', onclick: togglePreview, title: tr('Ctrl/Cmd+E') }, S.preview ? tr('Edit') : tr('Preview')),
    h('button', { 'aria-label': tr('Settings'), onclick: (e) => { e.stopPropagation(); openSettings(); } }, tr('Settings')));
  const doc = h('div', { class: 'doc', id: 'doc' });
  // on a phone the sidebar is a drawer over the note; tapping beside it closes it
  const scrim = h('div', { class: 'scrim', 'aria-hidden': 'true', onclick: () => setNav(false) });
  $app.append(h('div', { class: 'shell' }, side, scrim, h('main', {}, top, doc)));
  applySide(); renderTree(); renderDoc();
  if (S.mobile) swipeHint();
}

/* Phones open the sidebar with a swipe; the Menu button stays for screen readers and switch
 * control only. Until the swipe has been used once, the drawer peeks out and a hint says so
 * (once per start of the app). */
let hinted = false;
const learned = () => { try { return localStorage.getItem('can.swiped') === '1'; } catch (_) { return true; } };
export function swipeLearned() { try { localStorage.setItem('can.swiped', '1'); } catch (_) { /* optional */ } document.querySelector('.swipehint')?.remove(); }
function swipeHint() {
  if (hinted || learned()) return; hinted = true;
  let waited = 0;
  const show = () => {
    const shell = document.querySelector('.shell'); if (!shell || S.view !== 'main' || S.nav) return;
    if (!matchMedia('(max-width:720px)').matches) { hinted = false; return; }   // a tablet: the list is on screen
    // never on top of a first-run sheet, a dialog or a menu: wait (up to 2 minutes) until they close
    if (document.querySelector('.ov,.menu')) { if ((waited += 500) < 120000) setTimeout(show, 500); return; }
    const tip = h('div', { class: 'swipehint', 'aria-hidden': 'true' }, h('span', { class: 'arrow', 'aria-hidden': 'true' }, '›'), tr('Swipe right for your notes'));
    document.body.append(tip); shell.classList.add('peek');
    const done = () => { tip.classList.add('out'); setTimeout(() => tip.remove(), 400); shell.classList.remove('peek'); document.removeEventListener('touchstart', done, true); };
    document.addEventListener('touchstart', done, true); setTimeout(done, 6000);
  };
  setTimeout(show, 700);
}

export function flat(node, depth, out) { for (const f of node.folders) { out.push([f, depth]); flat(f, depth + 1, out); } return out; }

export function setSide(v, tag) {
  S.side = v; S.tag = tag || ''; S.q = ''; const q = /** @type {HTMLInputElement | null} */ (document.querySelector('.search')); if (q) q.value = '';
  if (!S.sideOpen) toggleSide();
  renderTree();
}
export const vhead = (title, extra) => h('div', { class: 'vhead' },
  h('button', { type: 'button', class: 'back', 'aria-label': tr('Back to all notes'), onclick: () => setSide('tree') }, tr('‹ All notes')),
  h('span', { class: 'vt' }, title), extra || null);
export let treeGen = 0;
export async function renderTree() {
  const real = document.getElementById('tree'); if (!real) return;
  // rows are built off-screen; only the newest call is drawn (two redraws may overlap)
  const gen = ++treeGen, box = document.createDocumentFragment();
  try { await fillTree(box); } finally { if (gen === treeGen && real.isConnected) { clear(real); real.append(box); } }
}
export async function fillTree(box) {
  if (S.q.trim()) {
    const res = await A('search', { query: S.q.trim() });
    if (!res.length) box.append(h('div', { class: 'empty' }, tr('No matches')));
    for (const n of res) box.append(noteRow(n));
    return;
  }
  if (S.side === 'tags') {
    const tags = await A('tags'); box.append(vhead(tr('Tags')));
    if (!tags.length) box.append(h('div', { class: 'empty' }, tr('No tags yet. Write #tag anywhere in a note.')));
    for (const t of tags) box.append(h('div', { class: 'row', role: 'treeitem', tabindex: '0', onclick: () => setSide('tag', t.tag), onkeydown: (e) => { if (e.key === 'Enter') setSide('tag', t.tag); } },
      h('span', { class: 'caret' }, '#'), h('span', { class: 't' }, t.tag), h('span', { class: 'count' }, String(t.count))));
    return;
  }
  if (S.side === 'tag') {
    const res = await A('tag_notes', { tag: S.tag }); box.append(vhead('#' + S.tag));
    if (!res.length) box.append(h('div', { class: 'empty' }, tr('No notes with this tag.')));
    for (const n of res) box.append(noteRow(n));
    return;
  }
  if (S.side === 'archive') {
    const res = await A('archive'); box.append(vhead(tr('Archive|the view')));
    if (!res.length) box.append(h('div', { class: 'empty' }, tr('Nothing archived. Archived notes leave the list but stay searchable.')));
    for (const n of res) box.append(noteRow(n));
    return;
  }
  if (S.side === 'trash') {
    const res = await A('trash');
    box.append(vhead(tr('Trash'), res.length ? h('button', { type: 'button', class: 'del', onclick: emptyTrash }, tr('Empty')) : null));
    if (!res.length) box.append(h('div', { class: 'empty' }, tr('The trash is empty. Deleted items stay here for 30 days.')));
    for (const t of res) {
      const act = (e) => { e.stopPropagation(); menu(e.clientX, e.clientY, [[tr('Restore'), () => restoreItem(t.id)], [tr('Delete for good…'), () => deleteForever(t), 'del']]); };
      box.append(h('div', { class: 'row' + (S.sel === t.id ? ' sel' : ''), role: 'treeitem', tabindex: '0',
        onclick: () => { if (t.type === 'note') openNote(t.id); }, oncontextmenu: (e) => { e.preventDefault(); act(e); } },
        h('span', { class: 'caret' }, t.type === 'folder' ? '▸' : ''), h('span', { class: 't' }, (t.title || tr('Untitled'))),
        h('span', { class: 'count' }, ago(t.trashed)),
        h('button', { class: 'm', 'aria-label': tr('Trash actions'), onclick: act }, '⋯')));
    }
    return;
  }
  if (!S.tree.folders.length && !S.tree.notes.length) { box.append(h('div', { class: 'empty' }, tr('No notes yet.'))); return; }
  if ((S.tree.favorites || []).length) {
    box.append(h('div', { class: 'shead' }, tr('Favourites')), ...S.tree.favorites.map((n) => noteRow(n)), h('div', { class: 'shead' }, tr('Notes')));
  }
  box.append(...nodeRows(S.tree));
}
export function ago(ms) {
  const d = Math.floor((Date.now() - ms) / 86400000);
  return d <= 0 ? tr('today') : d === 1 ? tr('1 day ago') : tr('{n} days ago', { n: d });
}
export function nodeRows(node) {
  const rows = [];
  for (const f of node.folders) {
    const open = S.open.has(f.id);
    const frow = h('div', { class: 'row', role: 'treeitem', 'aria-expanded': String(open), tabindex: '0',
      onclick: () => { open ? S.open.delete(f.id) : S.open.add(f.id); renderTree(); },
      onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.currentTarget.click(); } },
      oncontextmenu: (e) => { e.preventDefault(); itemMenu(e.clientX, e.clientY, f, 'folder'); } },
      h('span', { class: 'caret' }, open ? '▾' : '▸'), h('span', { class: 't' }, f.name),
      h('button', { class: 'm', 'aria-label': tr('Folder actions'), onclick: (e) => { e.stopPropagation(); itemMenu(e.clientX, e.clientY, f, 'folder'); } }, '⋯'));
    dragRow(frow, f.id, 'folder');
    frow.addEventListener('dragover', (e) => { if (!S.drag || !canDrop(f.id)) return; e.preventDefault(); e.stopPropagation(); e.dataTransfer.dropEffect = 'move'; frow.classList.add('drop'); document.getElementById('tree')?.classList.remove('droproot'); });
    frow.addEventListener('dragleave', () => frow.classList.remove('drop'));
    frow.addEventListener('drop', (e) => { if (!S.drag || !canDrop(f.id)) return; e.preventDefault(); e.stopPropagation(); frow.classList.remove('drop'); doMove(f.id); });
    rows.push(frow);
    if (open) rows.push(h('div', { class: 'kids' }, ...nodeRows(f)));
  }
  for (const n of node.notes) rows.push(noteRow(n, node === S.tree ? null : node.id));
  return rows;
}
export function noteRow(n, parentId) {
  const row = h('div', { class: 'row' + (S.sel === n.id ? ' sel' : ''), role: 'treeitem', tabindex: '0',
    onclick: () => openNote(n.id),
    onkeydown: (e) => { if (e.key === 'Enter') openNote(n.id); },
    oncontextmenu: (e) => { e.preventDefault(); itemMenu(e.clientX, e.clientY, n, 'note'); } },
    h('span', { class: 'caret' }), h('span', { class: 't' }, n.title || tr('Untitled')),
    n.locked ? h('span', { class: 'badge', title: tr('Locked with its own password'), 'aria-label': 'locked' }, ICON_LOCK()) : null,
    n.pinned ? h('span', { class: 'badge', title: tr('Pinned'), 'aria-label': 'pinned' }, ICON_PIN()) : null,
    n.archived ? h('span', { class: 'count' }, tr('archived')) : null,
    h('button', { class: 'm', 'aria-label': tr('Note actions'), onclick: (e) => { e.stopPropagation(); itemMenu(e.clientX, e.clientY, n, 'note'); } }, '⋯'));
  dragRow(row, n.id, 'note');
  if (parentId !== undefined) {                                  // dropping on a note = move next to it (same folder)
    row.addEventListener('dragover', (e) => { if (!S.drag || !canDrop(parentId)) return; e.preventDefault(); e.stopPropagation(); e.dataTransfer.dropEffect = 'move'; row.classList.add('drop'); document.getElementById('tree')?.classList.remove('droproot'); });
    row.addEventListener('dragleave', () => row.classList.remove('drop'));
    row.addEventListener('drop', (e) => { if (!S.drag || !canDrop(parentId)) return; e.preventDefault(); e.stopPropagation(); row.classList.remove('drop'); doMove(parentId); });
  }
  return row;
}
