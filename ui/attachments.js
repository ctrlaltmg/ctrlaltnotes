/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: attachments (decrypted only into memory) and note passwords. */
import { A, S, h, toast } from './core.js';
import { edit, flush, insertAt, openNote, setStatus } from './editor.js';
import { tr } from './i18n.js';
import { dialog, refresh } from './menus.js';
import { newPasswordFields } from './passwords.js';
import { saveDownload } from './settings.js';
import { ICON_LOCK } from './sidebar.js';

/* ---------- attachments: encrypted in the vault, decrypted only into memory ---------- */
export function b64url(bytes) {
  let bin = ''; for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}
export function unb64url(s) {
  const b = s.replace(/-/g, '+').replace(/_/g, '/'); const bin = atob(b + '='.repeat((4 - (b.length % 4)) % 4));
  const out = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i); return out;
}
export async function loadAttachment(id) {
  if (S.blobs.has(id)) return S.blobs.get(id);
  try {
    const r = await A('get_attachment', { id });
    if (!/^image\/(png|jpeg|gif|webp)$/.test(r.mime)) return null;     // only real images are shown inline
    const u = URL.createObjectURL(new Blob([unb64url(r.data)], { type: r.mime }));
    S.blobs.set(id, u); return u;
  } catch (_) { return null; }
}
export async function saveAttachment(id, name) {
  try {
    if (S.canPick) { await A('save_attachment', { id, name }); toast(tr('Saved. The saved copy is not encrypted.')); return; }
    const r = await A('get_attachment', { id });
    saveDownload({ data: r.data, mime: r.mime === 'application/pdf' ? r.mime : 'application/octet-stream', name: r.name });
    toast(tr('Downloaded. The downloaded copy is not encrypted.'));
  } catch (e) { if (e.code !== 'cancelled') toast(e.message); }
}
export const MAX_ATTACH = 4 * 1024 * 1024;
/* `at` is the editor's textarea, or a function giving the one to insert into when a file is
 * ready (the phone editor may be editing another block by then). */
export async function attachFiles(files, at) {
  if (!S.note) return;
  const note = S.note.id;
  for (const f of files.slice(0, 20)) {
    if (f.size > MAX_ATTACH) { toast(tr('“{name}” is larger than 4 MB.', { name: f.name })); continue; }
    try {
      setStatus(tr('Encrypting {name}…', { name: f.name }));
      const data = b64url(new Uint8Array(await f.arrayBuffer()));
      const r = await A('add_attachment', { note, name: f.name || tr('pasted image'), data });
      const label = (r.name || 'file').replace(/[[\]()]/g, '');
      const md = (r.mime.startsWith('image/') ? '![' + label + ']' : '[' + label + ']') + '(attachment:' + r.id + ')';
      if (!S.note || S.note.id !== note) return;          // another note is open now
      const ta = typeof at === 'function' ? at() : at;
      const before = ta.value.slice(0, ta.selectionStart);
      const sep = before === '' || before.endsWith('\n') ? '' : '\n';      // always on a line of its own
      edit(ta, insertAt(sep + md + '\n'));       // edit() fires 'input': saved and previewed like typing
      if (r.mime.startsWith('image/')) toast(tr('Image attached. Location and camera details were removed.'));
    } catch (e) { toast(e.message || tr('Could not attach the file.')); }
  }
}

/* ---------- a second password on one note ---------- */
export function lockPanel(n) {
  const err = h('div', { class: 'err', role: 'alert' });
  const pw = h('input', { type: 'password', autocomplete: 'off', placeholder: tr('Note password'), 'aria-label': tr('Note password') });
  const form = h('form', { class: 'lockpanel', onsubmit: async (e) => {
    e.preventDefault(); err.textContent = '';
    try { await A('open_note', { id: n.id, password: pw.value }); pw.value = ''; await openNote(n.id); }
    catch (x) { pw.value = ''; err.textContent = x.code === 'throttled' ? tr('Too many attempts. Wait {n}s.', { n: x.retry }) : tr('Wrong note password.'); }
  } }, h('div', { class: 'lockico' }, ICON_LOCK()), h('p', {}, tr('This note is locked with its own password. Its text stays encrypted, even while the vault is open.')),
    pw, h('button', { type: 'submit', class: 'primary' }, tr('Open note')), err);
  setTimeout(() => pw.focus(), 0);
  return form;
}
export async function closeLockedNote() {
  await flush(); if (!S.note) return;
  try { await A('close_note', { id: S.note.id }); await openNote(S.note.id); } catch (e) { toast(e.message); }
}
export async function lockNote(id) {
  await flush();
  const err = h('div', { class: 'err' });
  const go = h('button', { type: 'submit', class: 'primary', disabled: true }, tr('Lock note'));
  const f = newPasswordFields((ok) => { go.disabled = !ok; });
  const form = h('form', { class: 'dlg', role: 'dialog', 'aria-label': tr('Lock note') }, h('h2', {}, tr('Lock this note with a password')),
    h('div', { class: 'hint' }, tr('The note’s text is encrypted again with this password, so it stays unreadable even while the vault is open. If you forget it, the text cannot be recovered: the vault password and recovery key do not open it. Its saved versions are deleted.')),
    f.node, err, h('div', { class: 'btns' }, h('button', { type: 'button', onclick: () => ov.remove() }, tr('Cancel')), go));
  const ov = h('div', { class: 'ov' }, form);
  ov.addEventListener('click', (e) => e.stopPropagation());
  ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') ov.remove(); });
  form.addEventListener('submit', async (e) => {
    e.preventDefault(); err.textContent = ''; go.disabled = true;
    try { await A('lock_note', { id, password: f.pw.value }); f.reset(); ov.remove(); await refresh(); if (S.sel === id) await openNote(id); toast(tr('Note locked.')); }
    catch (x) { err.textContent = x.message || tr('Could not lock the note.'); go.disabled = !f.state.valid; }
  });
  document.body.append(ov); f.focus();
}
export async function removeLock(id) {
  const r = await dialog(tr('Remove the note lock'), [{ name: 'pw', label: tr('Note password'), type: 'password' }], tr('Remove lock'),
    h('div', { class: 'hint' }, tr('The note will be protected by the vault password only, like your other notes.')));
  if (!r) return;
  try { await A('remove_note_lock', { id, password: r.pw }); await refresh(); if (S.sel === id) await openNote(id); toast(tr('Lock removed.')); }
  catch (e) { toast(e.code === 'throttled' ? tr('Too many attempts. Wait {n}s.', { n: e.retry }) : tr('Wrong note password.')); }
}
