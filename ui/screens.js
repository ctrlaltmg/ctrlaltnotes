/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: first run, recovery key, joining, unlock and the main screen. */
import { $app, A, S, api, applyTheme, bioLabel, bioUnlock, brand, h, toast, wipe } from './core.js';
import { LANGUAGES, languageCode, languagePref, setLanguage, systemLanguage, tr } from './i18n.js';
import { startAutoSync } from './main.js';
import { dialog } from './menus.js';
import { newPasswordFields } from './passwords.js';
import { chooseSync } from './settings.js';
import { draw } from './sidebar.js';

/* ---------- screens: first run ---------- */
/* Step 1 of the first run: the language, before anything else. Later it is changed in Settings
 * only (it is not offered on the unlock screen). */
export function showWelcome(note) {
  S.view = 'welcome'; wipe();
  const nameOf = (c) => (LANGUAGES.find(([x]) => x === c) || LANGUAGES[0])[1];
  const choices = [['system', tr('System ({name})', { name: nameOf(systemLanguage()) })], ...LANGUAGES];
  const err = h('div', { class: 'err', role: 'alert' }, note || '');
  const pick = async (v) => {
    err.textContent = '';
    try { await A('set_language', { language: v }); } catch (e) { err.textContent = e.message || tr('Could not save the setting.'); return; }
    setLanguage(v); showWelcome(note);       // redraw in the chosen language
  };
  const list = h('div', { class: 'langs', role: 'radiogroup', 'aria-label': tr('Language') },
    ...choices.map(([v, l]) => h('button', { type: 'button', class: 'lang' + (v === languagePref() ? ' on' : ''), role: 'radio', 'aria-checked': String(v === languagePref()), lang: v === 'system' ? null : v, onclick: () => pick(v) }, l)));
  const go = h('button', { class: 'go', type: 'button', onclick: () => showCreate(note) }, tr('Continue'));
  $app.append(h('div', { class: 'lock' }, h('div', { class: 'form' },
    brand(), h('h1', {}, tr('Choose your language')), h('div', { class: 'sub' }, tr('You can change it later in Settings.')),
    list, go, err)));
  go.focus();
}

export function showCreate(note) {
  S.view = 'create'; wipe();
  const err = h('div', { class: 'err', role: 'alert' }, note || '');
  const go = h('button', { class: 'go', type: 'submit', disabled: true }, tr('Create encrypted vault'));
  const f = newPasswordFields((ok) => { go.disabled = !ok; });
  const form = h('form', { onsubmit: async (ev) => {
    ev.preventDefault(); err.textContent = ''; go.disabled = true;
    try {
      let pw = f.pw.value;
      const r = await A('create_vault', { password: pw }); f.reset();
      showRecovery(r.recovery_key, async () => { await showMain(); await offerQuick(pw); pw = ''; await offerSync(); });
    }
    catch (e) { err.textContent = e.message || tr('Could not create the vault.'); go.disabled = !f.state.valid; }
  } }, brand(), h('h1', {}, tr('Create your vault')), h('div', { class: 'sub' }, tr('Everything is encrypted on this device before it is stored or synced.')),
    f.node, go, err,
    (S.canPick || S.canPickFile) ? h('button', { type: 'button', class: 'link', onclick: () => showJoin() }, tr('I already have a vault in my cloud storage')) : null,
    vaultSwitcher(err));
  $app.append(h('div', { class: 'lock' }, form)); if (!S.mobile) f.focus();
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
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: tr('Vault password'), 'aria-label': tr('Vault password'), autofocus: !S.mobile });
  const go = async (kind) => {
    err.textContent = '';
    try { let p = pw.value; await A('join_vault', { kind, password: p }); pw.value = ''; await showMain(); await offerQuick(p); p = ''; }
    catch (e) { pw.value = ''; if (e.code === 'cancelled') return; err.textContent = e.code === 'throttled' ? tr('Too many attempts. Wait {n}s.', { n: e.retry }) : (e.message || tr('Could not join.')); }
  };
  $app.append(h('div', { class: 'lock' }, h('div', { class: 'form' },
    brand(), h('h1', {}, tr('Use an existing vault')),
    h('div', { class: 'sub' }, S.canPick ? tr('Enter the vault password, then choose where your synced vault is (a cloud-synced folder, or a single vault file).')
      : tr('Enter the vault password, then choose your vault\'s sync file (.canb) in Google Drive, iCloud Drive or another cloud app. On a computer, set it in Settings → Sync → File…')),
    pw, S.canPick ? h('div', { class: 'row2' },
      h('button', { type: 'button', class: 'go', onclick: () => go('folder') }, tr('Choose folder…')),
      h('button', { type: 'button', class: 'go', onclick: () => go('bundle') }, tr('Choose file…')))
      : h('button', { type: 'button', class: 'go', onclick: () => go('bundle') }, tr('Choose file…')),
    err, h('button', { type: 'button', class: 'link', onclick: () => showCreate() }, tr('Back')))));
  if (!S.mobile) pw.focus();
}

/* Right after creating or opening a vault on a phone: unlock it with a fingerprint or face from
 * now on? Uses the password just typed (it never leaves this function), so it is not asked again. */
export async function offerQuick(password) {
  if (!S.deviceQuick || S.quick || !password) return;
  const r = await dialog(tr('Unlock with your fingerprint or face?'), [], tr('Turn on'),
    h('div', { class: 'hint' }, tr('Next time, open your notes with your fingerprint or face instead of typing the password. Your password and recovery key keep working.')),
    [[tr('Not now'), null]]);
  if (!r) return;
  try { await A('quick_enroll_device', { password, label: bioLabel(), lang: languageCode() }); await refreshStatus(); toast(tr('Enabled.')); }
  catch (e) { if (e.code !== 'cancelled') toast(e.message || tr('Could not set up.')); }
}

/* Right after creating a vault (desktop): sync is on by default once a location is chosen. */
export async function offerSync() {
  if (S.sync) return;
  if (!S.canPick) {
    if (!S.canPickFile) return;
    const r = await dialog(tr('Sync your notes'), [], tr('New sync file…'),
      h('div', { class: 'hint' }, tr('Choose where to keep an encrypted sync file, for example Google Drive or iCloud Drive. Your computers can then use the same file. You can change this later in Settings.')),
      [[tr('Existing file…'), 'open'], [tr('Skip'), null]]);
    if (!r) return;
    await chooseSync('bundle', r.alt !== 'open');
    return;
  }
  const r = await dialog(tr('Sync your notes'), [], tr('Choose cloud folder…'),
    h('div', { class: 'hint' }, tr('Pick the folder your cloud service (Proton Drive, iCloud, Dropbox…) keeps in sync. Notes will then sync automatically, always encrypted. You can change this later in Settings.')),
    [[tr('Single file…'), 'bundle'], [tr('Skip'), null]]);
  if (!r) return;
  await chooseSync(r.alt || 'folder');
}

/* Show whichever screen fits the current vault folder. */
export async function route(note) {
  const st = await refreshStatus();
  if (!st.exists) showWelcome(note); else if (!st.unlocked) showUnlock(note); else await showMain();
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
  const pw = h('input', { type: 'password', autocomplete: 'current-password', placeholder: tr('Password'), 'aria-label': tr('Password'), autofocus: !S.mobile });
  const alt = h('button', { type: 'button', class: 'alt' }, tr('Use recovery key'));
  alt.addEventListener('click', () => { useRec = !useRec; pw.type = useRec ? 'text' : 'password'; pw.placeholder = useRec ? tr('Recovery key') : tr('Password'); pw.setAttribute('aria-label', pw.placeholder); pw.value = ''; alt.textContent = useRec ? tr('Use password') : tr('Use recovery key'); pw.focus(); });
  const failMsg = (e) => (e.code === 'throttled' ? tr('Too many attempts. Wait {n}s.', { n: e.retry }) : null);
  const key = h('button', { type: 'button', class: 'go alt2', hidden: true, onclick: async () => {
    err.textContent = '';
    try {
      if (S.deviceQuick) await A('unlock_quick_device', { lang: languageCode() });
      else { const info = await api('quick_info'); const secret = await window.CANQuick.getSecret(info); await A('unlock_quick', { secret }); }
      await showMain();
    }
    catch (e) { if (e.code === 'cancelled') return; err.textContent = failMsg(e) || e.message || tr('Could not unlock.'); }
  } }, tr('Unlock with security key / fingerprint'));
  api('status').then((st) => {
    S.deviceQuick = !!st.device_quick; S.deviceQuickKind = st.device_quick_kind || '';
    if (S.deviceQuick) key.textContent = bioUnlock();
    if (st.quick && (S.deviceQuick || window.CANQuick.supported())) {
      key.hidden = false;
      // phones ask for the face or fingerprint at once, but only with the app in front
      if (S.deviceQuick) { if (S.away) S.pendingBio = () => { if (S.view === 'unlock') key.click(); }; else key.click(); }
    }
  }).catch(() => {});
  const form = h('form', { onsubmit: async (ev) => {
    ev.preventDefault(); err.textContent = '';
    try { await A('unlock', useRec ? { recovery: pw.value } : { password: pw.value }); pw.value = ''; await showMain(); }
    catch (e) { pw.value = ''; err.textContent = failMsg(e) || tr('Could not unlock.'); }
  } }, brand(), pw, h('button', { class: 'go', type: 'submit' }, tr('Unlock')), key, err, alt, vaultSwitcher(err));
  $app.append(h('div', { class: 'lock' }, form));
  if (!S.mobile) pw.focus();                       // phones: iOS would then ignore the tap that opens the keyboard
}

/* ---------- main ---------- */
export async function refreshStatus() {
  const st = await api('status');
  S.sync = st.sync; S.syncLabel = st.sync_label || ''; S.canPick = !!st.can_pick; S.canPickFile = !!st.can_pick_file; S.deviceQuick = !!st.device_quick; S.deviceQuickKind = st.device_quick_kind || ''; S.mobile = !!st.mobile; S.inkText = !!st.ink_text; document.documentElement.classList.toggle('phone', S.mobile); S.idle = st.idle_lock || 300; S.quick = !!st.quick;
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
