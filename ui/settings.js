/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: the settings popup, password and key changes, export. */
import { A, S, THEMES, applyTheme, bioLabel, clear, h, toast } from './core.js';
import { flush, renderDoc } from './editor.js';
import { importNotes } from './extras.js';
import { LANGUAGES, languageCode, languagePref, setLanguage, systemLanguage, tr } from './i18n.js';
import { doSync, startAutoSync } from './main.js';
import { closeMenus, dialog } from './menus.js';
import { newPasswordFields } from './passwords.js';
import { refreshStatus, showMain, showRecovery } from './screens.js';
import { draw } from './sidebar.js';

/* ---------- settings popup ---------- */
/* One place that changes a preference: saves it, then repaints what depends on it. */
export async function setPref(key, value) {
  await A('set_settings', { [key]: value }); S.set[key] = value;
  if (key === 'live_preview') draw();
  else if (key === 'toolbar') renderDoc(); else if (key === 'daily_note') draw(); else if (key === 'auto_sync') startAutoSync();
}
export function toggle(label, desc, key, onSet) {
  const sw = h('button', { type: 'button', class: 'sw', role: 'switch', id: 'set-' + key, 'aria-label': label, 'aria-checked': String(!!S.set[key]) });
  const paint = () => sw.setAttribute('aria-checked', String(!!S.set[key]));
  sw.addEventListener('click', async (e) => {
    e.stopPropagation();
    try { await setPref(key, !S.set[key]); if (onSet) onSet(); } catch (err) { toast(err.message || tr('Could not save the setting.')); }
    paint();
  });
  return h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, label), h('small', {}, desc)), sw);
}
export const LOCK_CHOICES = () => /** @type {[number, string][]} */ ([[60, tr('1 minute')], [120, tr('2 minutes')], [300, tr('5 minutes')], [600, tr('10 minutes')], [900, tr('15 minutes')], [1800, tr('30 minutes')], [3600, tr('1 hour')], [7200, tr('2 hours')], [0, tr('Never')]]);
export function autoLockRow() {
  const cur = S.set.auto_lock;
  const base = LOCK_CHOICES();
  const choices = base.some(([v]) => v === cur) ? base : [/** @type {[number, string]} */ ([cur, cur % 60 ? tr('{n} seconds', { n: cur }) : tr('{n} minutes', { n: cur / 60 })]), ...base].sort((a, b) => (a[0] || 1e9) - (b[0] || 1e9));
  const sel = h('select', { id: 'set-auto_lock', 'aria-label': tr('Auto-lock after') }, ...choices.map(([v, l]) => { const o = h('option', { value: String(v) }, l); if (v === cur) o.selected = true; return o; }));
  const small = h('small', {}, cur === 0 ? tr('Never locks by itself. Anyone who can use this computer can read your notes until you lock, close the window or quit.') : tr('Locks after this much inactivity, when the window closes, and on quit.'));
  sel.addEventListener('change', async () => {
    const v = parseInt(sel.value, 10);
    try { await A('set_settings', { auto_lock: v }); S.set.auto_lock = v; S.idle = v; small.textContent = v === 0 ? tr('Never locks by itself. Anyone who can use this computer can read your notes until you lock, close the window or quit.') : tr('Locks after this much inactivity, when the window closes, and on quit.'); }
    catch (e) { toast(e.message); sel.value = String(S.set.auto_lock); }
  });
  return h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Auto-lock after')), small), sel);
}
/* Phones: lock when the app leaves the screen (another app, the home screen, the app switcher). */
export function leaveLockRow() {
  const choices = /** @type {[number, string][]} */ ([[0, tr('Immediately')], [30, tr('After 30 seconds')], [60, tr('After 1 minute')], [300, tr('After 5 minutes')], [-1, tr('Off')]]);
  const sel = h('select', { id: 'set-leave_lock', 'aria-label': tr('Lock when leaving the app') }, ...choices.map(([v, l]) => { const o = h('option', { value: String(v) }, l); if (v === S.set.leave_lock) o.selected = true; return o; }));
  const say = (v) => (v < 0 ? tr('Stays open when you switch apps, until it locks after inactivity. Anyone who picks up your unlocked phone can read your notes.') : tr('Locks when you switch to another app or go to the home screen. Choosing a file, or unlocking with your face or fingerprint, inside the app does not count.'));
  const small = h('small', {}, say(S.set.leave_lock));
  sel.addEventListener('change', async () => {
    const v = parseInt(sel.value, 10);
    try { await A('set_settings', { leave_lock: v }); S.set.leave_lock = v; small.textContent = say(v); }
    catch (e) { toast(e.message); sel.value = String(S.set.leave_lock); }
  });
  return h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Lock when leaving the app')), small), sel);
}
export function openSettings() {
  closeMenus();
  document.querySelectorAll('.ov').forEach((n) => n.remove());
  const body = h('div', { class: 'sbody' });
  const close = () => { ov.remove(); };
  const render = () => {
    clear(body);
    /* Appearance (first) */
    const th = h('select', { id: 'set-theme', 'aria-label': tr('Theme') }, ...THEMES().map(([v, l]) => { const o = h('option', { value: v }, l); if (v === S.theme) o.selected = true; return o; }));
    th.addEventListener('change', async () => {
      const prev = S.theme; applyTheme(th.value);
      try { await A('set_theme', { theme: th.value }); } catch (e) { applyTheme(prev); th.value = prev; toast(e.message || tr('Could not save the setting.')); }
    });
    // each language is listed in its own name; "System" says which one that is now
    const nameOf = (c) => (LANGUAGES.find(([x]) => x === c) || LANGUAGES[0])[1];
    const lang = h('select', { id: 'set-language', 'aria-label': tr('Language') },
      ...[['system', tr('System ({name})', { name: nameOf(systemLanguage()) })], ...LANGUAGES].map(([v, l]) => { const o = h('option', { value: v }, l); if (v === languagePref()) o.selected = true; return o; }));
    lang.addEventListener('change', async () => {
      const prev = languagePref();
      try { await A('set_language', { language: lang.value }); } catch (e) { lang.value = prev; toast(e.message || tr('Could not save the setting.')); return; }
      setLanguage(lang.value);
      draw(); openSettings();        // redraw everything in the new language, with Settings still open
    });
    body.append(h('h3', {}, tr('Appearance')),
      h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Theme')), h('small', {}, tr('Dark, light, or follow the operating system setting.'))), th),
      h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Language')), h('small', {}, tr('The language of the app. System follows your computer or phone.'))), lang));
    /* Security */
    const canQuick = S.deviceQuick || window.CANQuick.supported();
    const quickRow = h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, S.deviceQuick ? bioLabel() : tr('Security key / fingerprint unlock')),
      h('small', {}, !canQuick ? tr('Not available on this device. Your password and recovery key still work.') : S.quick ? tr('Enabled. Your password and recovery key still work.')
        : S.deviceQuick ? tr('Unlock with your fingerprint or face instead of typing the password.') : tr('Unlock with a YubiKey, Touch ID or Windows Hello instead of typing the password.'))),
      canQuick ? h('button', { onclick: S.quick ? removeQuick : enrollQuick }, S.quick ? tr('Remove') : tr('Set up…')) : null);
    body.append(h('h3', {}, tr('Security')),
      h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Password')), h('small', {}, tr('Changing it issues a new recovery key and removes security-key unlock.'))), h('button', { onclick: () => { close(); changePassword(); } }, tr('Change…'))),
      h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Encryption key')), h('small', {}, tr('Re-encrypts every note with a new key, so an old copy of the key reads nothing new. Issues a new recovery key; your other devices switch at their next unlock.'))), h('button', { onclick: () => { close(); rotateKey(); } }, tr('Replace…'))),
      quickRow,
      autoLockRow(),
      S.mobile ? leaveLockRow() : null,
      h('h3', {}, tr('Sync')),
      toggle(tr('Sync automatically'), S.sync ? tr('Syncs with “{place}” every {n} s while the vault is unlocked.', { place: S.syncLabel, n: S.set.sync_interval }) : tr('Takes effect once a sync location is chosen.'), 'auto_sync'));
    const iv = h('select', { 'aria-label': tr('Sync interval') }, ...[[15, tr('15 seconds')], [30, tr('30 seconds')], [60, tr('1 minute')], [300, tr('5 minutes')], [900, tr('15 minutes')]].map(([v, l]) => { const o = h('option', { value: String(v) }, l); if (v === S.set.sync_interval) o.selected = true; return o; }));
    iv.addEventListener('change', async () => { try { await A('set_settings', { sync_interval: parseInt(iv.value, 10) }); S.set.sync_interval = parseInt(iv.value, 10); startAutoSync(); } catch (e) { toast(e.message); } });
    body.append(h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Sync interval'))), iv));
    if (S.mobile && !S.canPickFile) {
      body.append(h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Sync location')), h('small', {}, tr('Not available on phones yet: phones cannot share a folder with your cloud app. Notes stay on this phone, encrypted.')))));
    }
    if (S.canPickFile && !S.canPick) {
      body.append(h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Sync location')), h('small', {}, S.sync ? tr('File: {place}', { place: S.syncLabel }) : tr('Not set'))),
        h('span', { class: 'btnrow' }, h('button', { onclick: () => chooseSync('bundle').then(render) }, tr('Existing file…')), h('button', { onclick: () => chooseSync('bundle', true).then(render) }, tr('New sync file…')),
          S.sync ? h('button', { onclick: async () => { await A('clear_sync'); await refreshStatus(); draw(); render(); } }, tr('Stop')) : null)));
    }
    if (S.canPick) {
      body.append(h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Sync location')), h('small', {}, S.sync ? (S.sync === 'folder' ? tr('Folder: {place}', { place: S.syncLabel }) : tr('File: {place}', { place: S.syncLabel })) : tr('Not set'))),
        h('span', { class: 'btnrow' }, h('button', { onclick: () => chooseSync('folder').then(render) }, tr('Folder…')), h('button', { onclick: () => chooseSync('bundle').then(render) }, tr('File…')),
          S.sync ? h('button', { onclick: async () => { await A('clear_sync'); await refreshStatus(); draw(); render(); } }, tr('Stop')) : null)));
    }
    /* Editor */
    body.append(h('h3', {}, tr('Editor')),
      toggle(tr('Live preview'), S.mobile ? tr('Your note stays formatted as you write: tap a paragraph to edit its Markdown, and it is formatted again when you move on. Off: only the Markdown editor.') : tr('Shows the formatted note next to the Markdown editor and updates it as you type. Off: only the Markdown editor.'), 'live_preview'),
      toggle(tr('Formatting toolbar'), tr('Buttons for bold, italic, underline, headings, lists, tables…'), 'toolbar'),
      toggle(tr('Daily note'), tr('A “Today” button that opens a note for each day in the “Daily notes” folder. Off: the button is hidden; existing daily notes stay where they are.'), 'daily_note'),
      h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('When the app opens')), h('small', {}, tr('What you see first after unlocking: an empty page, or the note you edited most recently.'))),
        (() => {
          const sel = h('select', { id: 'set-start_note', 'aria-label': tr('When the app opens') }, ...[['blank', tr('Blank page')], ['last', tr('Last edited note')]].map(([v, l]) => { const o = h('option', { value: v }, l); if (v === S.set.start_note) o.selected = true; return o; }));
          sel.addEventListener('change', async () => { try { await setPref('start_note', sel.value); } catch (e) { toast(e.message); sel.value = S.set.start_note; } });
          return sel;
        })()));
    /* Data */
    body.append(h('h3', {}, tr('Data')), h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Import notes')), h('small', {}, tr('From Evernote, Notion, Obsidian, Apple Notes, Google Keep, OneNote, Joplin, Bear, Standard Notes, Simplenote, Day One and more: a .zip, an .enex or a folder. Everything is encrypted as it is imported.'))), h('button', { onclick: () => { close(); importNotes(); } }, tr('Import…'))),
      h('div', { class: 'srow' }, h('span', { class: 'stext' }, h('b', {}, tr('Export to Markdown files')), h('small', {}, S.canPick ? tr('Choose which folders and notes to export. Exported files are NOT encrypted.') : tr('Choose which folders and notes to export. Your browser saves them to its Downloads folder. They are NOT encrypted.'))), h('button', { onclick: () => { close(); exportMd(); } }, tr('Export…'))));
  };
  async function enrollQuick() {
    if (S.deviceQuick) {
      const d = await dialog(tr('Set up security key / fingerprint'), [{ name: 'pw', label: tr('Current password'), type: 'password' }], tr('Continue'),
        h('div', { class: 'hint' }, tr('You will be asked to touch your key or use your fingerprint.')));
      if (!d) return;
      try { await A('quick_enroll_device', { password: d.pw, label: bioLabel(), lang: languageCode() }); await refreshStatus(); toast(tr('Enabled.')); render(); }
      catch (e) { if (e.code !== 'cancelled') toast(e.message || tr('Could not set up.')); }
      return;
    }
    const r = await dialog(tr('Set up security key / fingerprint'), [{ name: 'pw', label: tr('Current password'), type: 'password' }, { name: 'label', label: tr('Name (e.g. YubiKey)'), value: tr('Security key') }], tr('Continue'),
      h('div', { class: 'hint' }, tr('You will be asked to touch your key or use your fingerprint.')));
    if (!r) return;
    try {
      const info = await window.CANQuick.enroll();
      await A('quick_enroll', { password: r.pw, secret: info.secret, cred_id: info.cred_id, salt: info.salt, rp_id: info.rp_id, label: r.label || tr('Security key') });
      await refreshStatus(); toast(tr('Enabled.')); render();
    } catch (e) { toast(e.message || tr('Could not set up.')); }
  }
  async function removeQuick() { try { await A('quick_remove'); await refreshStatus(); render(); toast(tr('Removed.')); } catch (e) { toast(e.message); } }
  const ov = h('div', { class: 'ov' }, h('div', { class: 'dlg wide', role: 'dialog', 'aria-label': tr('Settings') },
    h('div', { class: 'dhead' }, h('h2', {}, tr('Settings')), h('button', { 'aria-label': tr('Close settings'), onclick: close }, tr('Close'))), body));
  ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') close(); });
  ov.addEventListener('click', (e) => { e.stopPropagation(); if (e.target === ov) close(); });
  render(); document.body.append(ov);
}
export async function chooseSync(kind, create) {
  try { await A('set_sync', create ? { kind, create: true } : { kind }); await refreshStatus(); draw(); startAutoSync(); toast(tr('Sync location set.')); doSync(true); }
  catch (e) { if (e.code !== 'cancelled') toast(e.message); }
}
export async function changePassword() {
  await flush();
  const err = h('div', { class: 'err' });
  const old = h('input', { type: 'password', autocomplete: 'current-password', placeholder: tr('Current password'), 'aria-label': tr('Current password') });
  const go = h('button', { type: 'submit', class: 'primary', disabled: true }, tr('Change'));
  const f = newPasswordFields((ok) => { go.disabled = !ok; });
  const form = h('form', { class: 'dlg', role: 'dialog', 'aria-label': tr('Change password') }, h('h2', {}, tr('Change password')), old, f.node, err,
    h('div', { class: 'btns' }, h('button', { type: 'button', onclick: () => ov.remove() }, tr('Cancel')), go));
  const ov = h('div', { class: 'ov' }, form);
  ov.addEventListener('click', (e) => e.stopPropagation());
  form.addEventListener('submit', async (e) => {
    e.preventDefault(); err.textContent = '';
    try { const r = await A('change_password', { old: old.value, new: f.pw.value }); ov.remove(); showRecovery(r.recovery_key, async () => { await showMain(); }, tr('Your NEW recovery key')); }
    catch (x) { err.textContent = x.message || tr('Could not change password.'); }
  });
  document.body.append(ov); old.focus();
}

export async function rotateKey() {
  await flush();
  const err = h('div', { class: 'err' });
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: tr('Password'), 'aria-label': tr('Password') });
  const go = h('button', { type: 'submit', class: 'primary' }, tr('Replace key'));
  const form = h('form', { class: 'dlg', role: 'dialog', 'aria-label': tr('Replace encryption key') }, h('h2', {}, tr('Replace encryption key')),
    h('p', {}, tr('Every note, version and attachment is encrypted again with a new key. Your password stays the same; you get a new recovery key and security-key unlock is removed. This can take a while for a large vault.')),
    pw, err, h('div', { class: 'btns' }, h('button', { type: 'button', onclick: () => ov.remove() }, tr('Cancel')), go));
  const ov = h('div', { class: 'ov' }, form);
  ov.addEventListener('click', (e) => e.stopPropagation());
  form.addEventListener('submit', async (e) => {
    e.preventDefault(); err.textContent = ''; go.disabled = true;
    try { const r = await A('rotate_key', { password: pw.value }); pw.value = ''; ov.remove(); showRecovery(r.recovery_key, async () => { await showMain(); }, tr('Your NEW recovery key')); }
    catch (x) { err.textContent = x.message || tr('Could not replace the key.'); go.disabled = false; }
  });
  document.body.append(ov); pw.focus();
}

/* Hand a file to the browser's own download (lands in the Downloads folder). */
export function saveDownload(r) {
  const b64 = r.data.replace(/-/g, '+').replace(/_/g, '/');
  const bin = atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4));
  const bytes = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  const url = URL.createObjectURL(new Blob([bytes], { type: r.mime }));
  const a = h('a', { href: url, download: r.name, hidden: true }); document.body.append(a); a.click();
  setTimeout(() => { a.remove(); URL.revokeObjectURL(url); }, 4000);
}

/* ---------- export picker ---------- */
export async function exportMd() {
  await flush(); const tree = await A('tree');
  const picked = new Set(); const boxes = new Map();   // id -> checkbox
  const count = h('span', { class: 'hint' }, tr('Nothing selected'));
  const go = h('button', { type: 'button', class: 'primary', disabled: true }, S.canPick ? tr('Choose destination…') : tr('Download'));
  const upd = () => { count.textContent = picked.size ? tr('{n} item(s) selected (folders include everything inside)', { n: picked.size }) : tr('Nothing selected'); go.disabled = !picked.size; };
  const setAll = (node, on) => { for (const f of node.folders) { setOne(f.id, on); setAll(f, on); } for (const n of node.notes) setOne(n.id, on); };
  const setOne = (id, on) => { const b = boxes.get(id); if (b) b.checked = on; if (on) picked.add(id); else picked.delete(id); };
  const rows = (node, depth) => {
    const out = [];
    for (const f of node.folders) {
      const cb = h('input', { type: 'checkbox', 'aria-label': tr('Folder {name}', { name: f.name }) }); boxes.set(f.id, cb);
      cb.addEventListener('change', () => { setOne(f.id, cb.checked); setAll(f, cb.checked); upd(); });
      out.push(h('label', { class: 'xrow x' + Math.min(depth, 8) }, cb, h('span', { class: 'xf' }, '▾ ' + f.name)), ...rows(f, depth + 1));
    }
    for (const n of node.notes) {
      const cb = h('input', { type: 'checkbox', 'aria-label': tr('Note {title}', { title: n.title || tr('Untitled') }) }); boxes.set(n.id, cb);
      cb.addEventListener('change', () => { setOne(n.id, cb.checked); upd(); });
      out.push(h('label', { class: 'xrow x' + Math.min(depth, 8) }, cb, h('span', {}, n.title || tr('Untitled'))));
    }
    return out;
  };
  const list = h('div', { class: 'xlist' }, ...rows(tree, 0));
  if (!list.firstChild) list.append(h('div', { class: 'empty' }, tr('No notes yet.')));
  const all = h('button', { type: 'button', onclick: () => { setAll(tree, true); upd(); } }, tr('Select all'));
  const none = h('button', { type: 'button', onclick: () => { setAll(tree, false); picked.clear(); upd(); } }, tr('Clear'));
  const ov = h('div', { class: 'ov' }, h('div', { class: 'dlg wide', role: 'dialog', 'aria-label': tr('Export') },
    h('h2', {}, tr('Export to Markdown files')), h('div', { class: 'hint' }, tr('Exported files are NOT encrypted. Choose what to export:')),
    h('div', { class: 'btnrow' }, all, none), list, count,
    h('div', { class: 'btns' }, h('button', { type: 'button', onclick: () => ov.remove() }, tr('Cancel')), go)));
  ov.addEventListener('click', (e) => e.stopPropagation());
  go.addEventListener('click', async () => {
    try {
      if (S.canPick) { const r = await A('export_markdown', { ids: Array.from(picked) }); ov.remove(); toast(tr('Exported {n} note(s). They are unencrypted.', { n: r.count })); }
      else { const r = await A('export_download', { ids: Array.from(picked) }); saveDownload(r); ov.remove(); toast(tr('Downloaded {n} note(s) to your Downloads folder. They are unencrypted.', { n: r.count })); }
    }
    catch (e) { if (e.code !== 'cancelled') toast(e.message); }
  });
  document.body.append(ov);
}
