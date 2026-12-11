/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: first run, recovery key, joining, unlock and the main screen. */
import { $app, A, S, api, applyTheme, brand, h, toast, wipe } from './core.js';
import { languagePref, setLanguage, tr } from './i18n.js';
import { startAutoSync } from './main.js';
import { dialog } from './menus.js';
import { newPasswordFields } from './passwords.js';
import { chooseSync } from './settings.js';
import { draw } from './sidebar.js';

/* ---------- screens: first run ---------- */
export function showCreate(note) {
  S.view = 'create'; wipe();
  const err = h('div', { class: 'err', role: 'alert' }, note || '');
  const go = h('button', { class: 'go', type: 'submit', disabled: true }, tr('Create encrypted vault'));
  const f = newPasswordFields((ok) => { go.disabled = !ok; });
  const form = h('form', { onsubmit: async (ev) => {
    ev.preventDefault(); err.textContent = ''; go.disabled = true;
    try { const r = await A('create_vault', { password: f.pw.value }); f.reset(); showRecovery(r.recovery_key, async () => { await showMain(); offerSync(); }); }
    catch (e) { err.textContent = e.message || tr('Could not create the vault.'); go.disabled = !f.state.valid; }
  } }, brand(), h('h1', {}, tr('Create your vault')), h('div', { class: 'sub' }, tr('Everything is encrypted on this device before it is stored or synced.')),
    f.node, go, err,
    S.canPick ? h('button', { type: 'button', class: 'link', onclick: () => showJoin() }, tr('I already have a vault in my cloud storage')) : null,
    vaultSwitcher(err));
  $app.append(h('div', { class: 'lock' }, form)); f.focus();
}

export function showRecovery(key, next, title) {
  wipe();
  const copy = h('button', { type: 'button', onclick: async () => { try { await navigator.clipboard.writeText(key); toast(tr('Copied. Clear your clipboard after saving it.')); } catch (_) { toast(tr('Select the key and copy it manually.')); } } }, tr('Copy'));
  const ok = h('input', { type: 'checkbox', id: 'saved' });
  const go = h('button', { class: 'go', type: 'button', disabled: true, onclick: () => { key = ''; next(); } }, tr('Continue'));
  ok.addEventListener('change', () => { go.disabled = !ok.checked; });
  $app.append(h('div', { class: 'lock' }, h('div', { class: 'form' },
    brand(), h('h1', {}, title || tr('Your recovery key')),
    h('div', { class: 'sub' }, tr('If you forget your password, this key is the ONLY way back in. It is shown once and is not stored anywhere. Write it down and keep it somewhere safe and offline.')),
    h('div', { class: 'reckey', 'aria-label': tr('Recovery key') }, key), copy,
    h('label', { class: 'chk', for: 'saved' }, ok, tr('I have saved my recovery key.')), go)));
}

export function showJoin(note) {
  S.view = 'join'; wipe();
  const err = h('div', { class: 'err', role: 'alert' }, note || '');
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: tr('Vault password'), 'aria-label': tr('Vault password'), autofocus: true });
  const go = async (kind) => {
    err.textContent = '';
    try { await A('join_vault', { kind, password: pw.value }); pw.value = ''; await showMain(); }
    catch (e) { pw.value = ''; if (e.code === 'cancelled') return; err.textContent = e.code === 'throttled' ? tr('Too many attempts. Wait {n}s.', { n: e.retry }) : (e.message || tr('Could not join.')); }
  };
  $app.append(h('div', { class: 'lock' }, h('div', { class: 'form' },
    brand(), h('h1', {}, tr('Use an existing vault')),
    h('div', { class: 'sub' }, tr('Enter the vault password, then choose where your synced vault is (a cloud-synced folder, or a single vault file).')),
    pw, h('div', { class: 'row2' },
      h('button', { type: 'button', class: 'go', onclick: () => go('folder') }, tr('Choose folder…')),
      h('button', { type: 'button', class: 'go', onclick: () => go('bundle') }, tr('Choose file…'))),
    err, h('button', { type: 'button', class: 'link', onclick: () => showCreate() }, tr('Back')))));
  pw.focus();
}

/* Right after creating a vault (desktop): sync is on by default once a location is chosen. */
export async function offerSync() {
  if (!S.canPick || S.sync) return;
  const r = await dialog(tr('Sync your notes'), [], tr('Choose cloud folder…'),
    h('div', { class: 'hint' }, tr('Pick the folder your cloud service (Proton Drive, iCloud, Dropbox…) keeps in sync. Notes will then sync automatically, always encrypted. You can change this later in Settings.')),
    [[tr('Single file…'), 'bundle'], [tr('Skip'), null]]);
  if (!r) return;
  await chooseSync(r.alt || 'folder');
}

/* Show whichever screen fits the current vault folder. */
export async function route(note) {
  const st = await refreshStatus();
  if (!st.exists) showCreate(note); else if (!st.unlocked) showUnlock(note); else await showMain();
}

/* Quiet footer on the lock screens (desktop only): work in another vault folder instead.
 * The folder is chosen in a native dialog opened by the host; the page never sees a path. */
export function vaultSwitcher(err) {
  if (!S.canPick) return null;
  const pick = async (cmd) => {
    err.textContent = '';
    try { await api(cmd); await route(); }
    catch (e) { if (e.code === 'cancelled') return; err.textContent = e.message || tr('Could not open that folder.'); }
  };
  return h('div', { class: 'vaultsw' },
    S.vaultCustom ? h('span', { class: 'vname', title: S.vaultLabel }, tr('Vault: {name}', { name: S.vaultLabel })) : null,
    h('button', { type: 'button', onclick: () => pick('open_vault_folder') }, tr('Open a different vault folder…')),
    S.vaultCustom ? h('button', { type: 'button', onclick: () => pick('use_default_vault') }, tr('Use the default vault')) : null);
}

/* ---------- screens: unlock ---------- */
export function showUnlock(note) {
  S.view = 'unlock'; wipe();
  let useRec = false;
  const err = h('div', { class: 'err', role: 'alert' }, note || '');
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: tr('Password'), 'aria-label': tr('Password'), autofocus: true });
  const alt = h('button', { type: 'button', class: 'alt' }, tr('Use recovery key'));
  alt.addEventListener('click', () => { useRec = !useRec; pw.type = useRec ? 'text' : 'password'; pw.placeholder = useRec ? tr('Recovery key') : tr('Password'); pw.setAttribute('aria-label', pw.placeholder); pw.value = ''; alt.textContent = useRec ? tr('Use password') : tr('Use recovery key'); pw.focus(); });
  const failMsg = (e) => (e.code === 'throttled' ? tr('Too many attempts. Wait {n}s.', { n: e.retry }) : null);
  const key = h('button', { type: 'button', class: 'go alt2', hidden: true, onclick: async () => {
    err.textContent = '';
    try { const info = await api('quick_info'); const secret = await window.CANQuick.getSecret(info); await A('unlock_quick', { secret }); await showMain(); }
    catch (e) { err.textContent = failMsg(e) || e.message || tr('Could not unlock.'); }
  } }, tr('Unlock with security key / fingerprint'));
  api('status').then((st) => { if (st.quick && window.CANQuick.supported()) key.hidden = false; }).catch(() => {});
  const form = h('form', { onsubmit: async (ev) => {
    ev.preventDefault(); err.textContent = '';
    try { await A('unlock', useRec ? { recovery: pw.value } : { password: pw.value }); pw.value = ''; await showMain(); }
    catch (e) { pw.value = ''; err.textContent = failMsg(e) || tr('Could not unlock.'); }
  } }, brand(), pw, h('button', { class: 'go', type: 'submit' }, tr('Unlock')), key, err, alt, vaultSwitcher(err));
  $app.append(h('div', { class: 'lock' }, form)); pw.focus();
}

/* ---------- main ---------- */
export async function refreshStatus() {
  const st = await api('status');
  S.sync = st.sync; S.syncLabel = st.sync_label || ''; S.canPick = !!st.can_pick; S.mobile = !!st.mobile; S.idle = st.idle_lock || 300; S.quick = !!st.quick;
  S.vaultCustom = !!st.vault_custom; S.vaultLabel = st.vault_label || '';
  if (st.theme) applyTheme(st.theme);
  if (st.language && st.language !== languagePref()) setLanguage(st.language);
  if (st.settings) S.set = st.settings;
  return st;
}
export async function showMain() {
  const first = S.view !== 'main';
  S.view = 'main'; await refreshStatus(); await loadTree();
  if (first) { S.note = null; S.sel = null; }
  if (first && S.set.start_note === 'last') { const id = latestNoteId(S.tree); if (id) { try { S.note = await A('get_note', { id }); S.sel = id; } catch (_) { /* start blank */ } } }
  draw(); startAutoSync();
}
/* Id of the most recently edited note anywhere in the tree (null when there are none). */
export function latestNoteId(node) {
  let best = /** @type {any} */ (null);
  const walk = (n) => { for (const x of n.notes || []) if (!best || x.modified > best.modified) best = x; for (const f of n.folders || []) walk(f); };
  walk(node); return best ? best.id : null;
}
export async function loadTree() { S.tree = await A('tree'); }
