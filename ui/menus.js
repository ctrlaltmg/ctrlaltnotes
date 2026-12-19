/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: context menus, dialogs, pin / trash / restore / move / new. */
import { lockNote, removeLock } from './attachments.js';
import { A, S, h, showToast, toast } from './core.js';
import { flush, openNote, renderDoc } from './editor.js';
import { fillTemplate, showHistory, templates } from './extras.js';
import { tr } from './i18n.js';
import { loadTree } from './screens.js';
import { flat, renderTree } from './sidebar.js';

/* ---------- menus / dialogs ---------- */
export function closeMenus() { document.querySelectorAll('.menu:not(.dlg)').forEach((m) => m.remove()); }
document.addEventListener('click', closeMenus);
/* A touch or press anywhere outside a menu closes it. A click alone is not enough: iOS sends no click
 * for a tap on a blank area, and a drawing in a note stops its click from reaching the page. */
document.addEventListener('pointerdown', (e) => { if (!(/** @type {Element} */ (e.target)).closest?.('.menu')) closeMenus(); }, true);
export function menu(x, y, items) {
  closeMenus();
  const m = h('div', { class: 'menu', role: 'menu' }, ...items.map(([label, fn, cls]) => h('button', { role: 'menuitem', class: cls || '', onclick: (e) => { e.stopPropagation(); closeMenus(); fn(); } }, label)));
  m.style.left = Math.max(4, Math.min(x, innerWidth - 200)) + 'px'; m.style.top = Math.max(4, Math.min(y, innerHeight - 40 - items.length * 34)) + 'px';
  document.body.append(m);
}
/* Generic modal. fields: [{name,label,type,value}] -> resolves {name:value, alt} or null (cancel).
 * `altButtons` = [[label, value], ...] extra buttons that resolve with out.alt = value. */
export function dialog(title, fields, okLabel, extra, altButtons) {
  return new Promise((res) => {
    const inputs = {};
    const form = h('form', { class: 'dlg', role: 'dialog', 'aria-label': title },
      h('h2', {}, title), extra || null,
      ...fields.map((f) => { inputs[f.name] = h('input', { type: f.type || 'text', value: f.value || '', 'aria-label': f.label, placeholder: f.label, autocomplete: f.type === 'password' ? 'off' : 'on' }); return inputs[f.name]; }),
      // a button that answers null ("Not now", "Skip") already dismisses, so no second Cancel
      h('div', { class: 'btns' }, (altButtons || []).some(([, v]) => v === null) ? null : h('button', { type: 'button', onclick: () => done(null) }, tr('Cancel')),
        ...(altButtons || []).map(([l, v]) => h('button', { type: 'button', onclick: () => { const o = {}; for (const k in inputs) o[k] = inputs[k].value; o.alt = v; done(v === null ? null : o); } }, l)),
        h('button', { type: 'submit', class: 'primary' }, okLabel || 'OK')));
    const ov = h('div', { class: 'ov' }, form);
    const done = (v) => { ov.remove(); res(v); };
    form.addEventListener('submit', (e) => { e.preventDefault(); const out = {}; for (const k in inputs) out[k] = inputs[k].value; done(out); });
    ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') done(null); });
    ov.addEventListener('click', (e) => { e.stopPropagation(); });
    document.body.append(ov);
    const first = Object.values(inputs)[0]; if (first) { first.focus(); first.select(); } else { form.querySelector('.primary').focus(); }
  });
}
export const ask = async (label, initial) => { const r = await dialog(label, [{ name: 'v', label, value: initial }]); return r ? r.v : null; };

export function itemMenu(x, y, item, kind) {
  const items = [];
  if (kind === 'folder') items.push([tr('New note here'), () => newItem('note', item.id)], [tr('New subfolder'), () => newItem('folder', item.id)],
    [tr('Rename'), async () => { const v = await ask(tr('Folder name'), item.name); if (v) { await A('rename_folder', { id: item.id, name: v }); await refresh(); } }]);
  else {
    items.push([tr('Rename'), async () => { const v = await ask(tr('Title'), item.title); if (v) { await A('update_note', { id: item.id, title: v }); if (S.sel === item.id) await openNote(item.id); else await refresh(); } }],
      [item.pinned ? tr('Unpin') : tr('Pin to top'), () => setFlag(item.id, { pinned: !item.pinned })],
      [item.favorite ? tr('Remove from favourites') : tr('Add to favourites'), () => setFlag(item.id, { favorite: !item.favorite })],
      [item.archived ? tr('Move out of the archive') : tr('Archive'), () => setFlag(item.id, { archived: !item.archived })]);
    if (!item.locked) items.push([tr('History…'), () => showHistory(item.id)]);
    items.push(item.locked ? [tr('Remove note lock…'), () => removeLock(item.id)] : [tr('Lock with a password…'), () => lockNote(item.id)]);
  }
  items.push([tr('Move to…'), () => moveMenu(x, y, item)], [tr('Move to trash'), () => trashItem(item.id), 'del']);
  menu(x, y, items);
}
export async function setFlag(id, flags) {
  try { await A('set_note_flags', Object.assign({ id }, flags)); if (S.sel === id) S.note = await A('get_note', { id }); await refresh(); renderDoc(); }
  catch (e) { toast(e.message); }
}
export async function trashItem(id) {
  await flush();
  try {
    await A('trash_item', { id });
    if (S.sel === id) { S.sel = null; S.note = null; renderDoc(); }
    await refresh(); toastUndo(tr('Moved to the trash.'), async () => { await A('restore_item', { id }); await refresh(); });
  } catch (e) { toast(e.message); }
}
export function toastUndo(msg, undo) {
  const b = h('button', { type: 'button', onclick: async () => { t.remove(); try { await undo(); } catch (e) { toast(e.message); } } }, tr('Undo'));
  const t = h('div', { class: 'toast', role: 'status' }, msg + ' ', b); showToast(t, 6000);
}
export async function restoreItem(id) { try { await A('restore_item', { id }); await refresh(); if (S.sel === id) await openNote(id); toast(tr('Restored.')); } catch (e) { toast(e.message); } }
export async function deleteForever(t) {
  const v = await ask(tr('Delete “{title}” for good? Type DELETE', { title: t.title || tr('Untitled') }), ''); if (v !== 'DELETE') return;
  try { await A('delete_forever', { id: t.id }); if (S.sel === t.id) { S.sel = null; S.note = null; renderDoc(); } await refresh(); } catch (e) { toast(e.message); }
}
export async function emptyTrash() {
  const v = await ask(tr('Empty the trash? This cannot be undone. Type DELETE'), ''); if (v !== 'DELETE') return;
  try { const r = await A('empty_trash'); S.sel = null; S.note = null; renderDoc(); await refresh(); toast(tr('Deleted {n} item(s) for good.', { n: r.count })); } catch (e) { toast(e.message); }
}
export function moveMenu(x, y, item) {
  const dests = [[tr('Top level'), null, 0], ...flat(S.tree, 1, []).map(([f, d]) => [f.name, f.id, d])];
  setTimeout(() => menu(x, y, dests.map(([name, id, d]) => ['  '.repeat(d) + name, async () => { try { await A('move_item', { id: item.id, parent: id }); await refresh(); } catch (e) { toast(e.message); } }])), 0);
}
export async function newItem(kind, parent) {
  const tpls = kind === 'note' ? templates() : [];
  let pick = null;
  if (tpls.length) {
    pick = h('select', { 'aria-label': tr('Template') }, h('option', { value: '' }, tr('Blank note')), ...tpls.map((t) => h('option', { value: t.id }, t.title || tr('Untitled'))));
  }
  const r0 = await dialog(kind === 'note' ? tr('Note title') : tr('Folder name'), [{ name: 'v', label: kind === 'note' ? tr('Note title') : tr('Folder name'), value: '' }], 'OK',
    pick ? h('label', { class: 'tplrow' }, tr('Template'), ' ', pick) : null);
  if (!r0) return; const name = r0.v;
  let body = '';
  if (pick && pick.value) { try { body = fillTemplate((await A('get_note', { id: pick.value })).body, name || tr('Untitled')); } catch (e) { toast(e.message); } }
  const r = await A(kind === 'note' ? 'create_note' : 'create_folder', kind === 'note' ? { title: name || tr('Untitled'), parent, body } : { name: name || tr('Untitled'), parent });
  if (parent) S.open.add(parent);
  await refresh(); if (kind === 'note') await openNote(r.id);
}
export async function refresh() { await loadTree(); await renderTree(); }
