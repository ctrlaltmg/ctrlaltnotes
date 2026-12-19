/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: sync, activity, the idle lock, and start-up (the entry module). */
import { $app, A, S, api, clear, h, setOnLocked, showToast, toast, wipe } from './core.js';
import { flush, renderDoc, setStatus, togglePreview } from './editor.js';
import { openSwitcher } from './extras.js';
import { tr } from './i18n.js';
import { loadTree, route, showUnlock } from './screens.js';
import { closeMenus } from './menus.js';
import { draw, renderTree, setNav, toggleSide } from './sidebar.js';

setOnLocked(() => showUnlock());

/* Touch screens have no right-click. Holding a finger still for half a second opens the menu a
 * right-click would (Android does this itself; whichever comes first wins, the other is dropped). */
/** @type {{ x: number, y: number, fired: boolean, timer: number } | null} */
let press = null;
document.addEventListener('pointerdown', (e) => {
  if (press) clearTimeout(press.timer);
  press = null;
  const t = /** @type {Element} */ (e.target);
  if (e.pointerType !== 'touch' || t.closest('input,textarea,select')) return;
  const p = { x: e.clientX, y: e.clientY, fired: false, timer: 0 };
  p.timer = setTimeout(() => {
    p.fired = true;
    t.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: p.x, clientY: p.y }));
  }, 500);
  press = p;
}, { passive: true });
document.addEventListener('pointermove', (e) => { if (press && !press.fired && Math.hypot(e.clientX - press.x, e.clientY - press.y) > 10) clearTimeout(press.timer); }, { passive: true });
['pointerup', 'pointercancel'].forEach((ev) => document.addEventListener(ev, () => { if (press) clearTimeout(press.timer); }, { passive: true }));
document.addEventListener('contextmenu', (e) => {           // the system's own long-press menu
  if (!e.isTrusted || !press) return;
  clearTimeout(press.timer);
  if (press.fired) { e.preventDefault(); e.stopImmediatePropagation(); }
}, true);
document.addEventListener('click', (e) => {                 // lifting the finger must not also tap what is under it
  if (press && press.fired) { press = null; e.preventDefault(); e.stopPropagation(); }
}, true);

/* ---------- sync ---------- */
export async function doSync(silent) {
  if (S.syncing || !S.sync) return; S.syncing = true;
  if (!silent) { await flush(); setStatus(tr('Syncing…')); }
  try {
    // `auto` calls do not count as user activity, so they never keep an idle vault unlocked
    const r = await A('sync_now', silent ? { auto: true } : {}); const changed = r.pulled > 0 || r.conflicts > 0 || r.merged > 0 || r.trashed_missing > 0;
    if (changed || !silent) {
      await loadTree();
      if (S.sel && !S.dirty) { try { const n = await A('get_note', { id: S.sel }); if (!S.note || n.modified !== S.note.modified) { S.note = n; if (!silent) draw(); else { renderDoc(); } } } catch (_) { S.sel = null; S.note = null; } }
      if (silent) renderTree(); else draw();
    }
    setStatus(tr('Synced {time}', { time: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) }), true);
    if (!silent) toast([tr('Pushed {pushed}, pulled {pulled}', { pushed: r.pushed, pulled: r.pulled }), r.merged ? tr('{n} edited on two devices, combined', { n: r.merged }) : null, r.conflicts ? tr('{n} conflict copy', { n: r.conflicts }) : null, r.errors ? tr('{n} rejected file(s)', { n: r.errors }) : null].filter(Boolean).join(', '));
    // shown even for automatic syncs: older copies should never appear on their own
    if (r.trashed_missing) showToast(h('div', { class: 'toast', role: 'alert' }, tr('This device had not synced for more than 180 days. {n} item(s) deleted elsewhere in the meantime were moved to the trash here instead of coming back. Restore them from the trash if you still need them.', { n: r.trashed_missing })), 12000);
    if (r.rolled_back) showToast(h('div', { class: 'toast', role: 'alert' }, r.rolled_back === 1 ? tr('The sync folder had an older copy of 1 item than this device. The newer copy was kept. If you did not restore a backup, check who can change that folder.') : tr('The sync folder had older copies of {n} items than this device. The newer copies were kept. If you did not restore a backup, check who can change that folder.', { n: r.rolled_back })), 12000);
  } catch (e) { if (e.code !== 'locked') { setStatus(tr('Sync failed'), false, e.message); if (!silent) toast(e.message); } }
  finally { S.syncing = false; }
}
export function startAutoSync() {
  clearInterval(S.syncTimer);
  if (S.view !== 'main' || !S.sync || !S.set.auto_sync) return;
  S.syncTimer = setInterval(() => { if (S.view === 'main' && !S.dirty && Date.now() - S.lastEdit > 3000) doSync(true); }, Math.max(15, S.set.sync_interval) * 1000);
  doSync(true);
}
export async function lockNow() { await flush(); try { await api('lock'); } catch (_) { /* already locked */ } showUnlock(); }

document.addEventListener('keydown', (e) => {
  if (!(e.ctrlKey || e.metaKey) || S.view !== 'main') return;
  if (e.key === 'l' || e.key === 'L') { e.preventDefault(); lockNow(); }
  if ((e.key === 'b' || e.key === 'B') && !(/** @type {Element} */ (e.target)).closest?.('textarea,input')) { e.preventDefault(); toggleSide(); }
  if (e.key === 'e' || e.key === 'E') { e.preventDefault(); togglePreview(); }
  if ((e.key === 'o' || e.key === 'O') && !e.altKey) { e.preventDefault(); openSwitcher(); }
});
window.addEventListener('blur', () => { if (S.view === 'main') flush(); });

/* Activity keeps the vault open; polling `status` and automatic sync never do. */
export let lastTouch = 0;
export function activity() {
  if (S.view !== 'main') return;
  const now = Date.now(); if (now - lastTouch < 5000) return; lastTouch = now;
  api('touch').catch(() => {});
}
['keydown', 'pointerdown', 'input', 'wheel'].forEach((ev) => document.addEventListener(ev, activity, { passive: true }));

/* Backend auto-lock (or lock elsewhere) -> clear the screen promptly. The app is told at once
 * (event); the test host is asked every 3 s. The app still checks every 30 s, in case an event
 * was missed. */
function lockedElsewhere(reason) { if (S.view === 'main') { wipe(); showUnlock(reason === 'away' ? '' : tr('Locked after inactivity.')); } }
const pushed = window.CAN.onEvent((ev, data) => {
  if (ev === 'locked') lockedElsewhere(data.reason);
  else if (ev === 'background') leaving();
  else if (ev === 'foreground') back();
});
setInterval(async () => {
  if (S.view !== 'main') return;
  try { const st = await api('status'); if (!st.unlocked) lockedElsewhere(); }
  catch (_) { /* transient */ }
}, pushed ? 30000 : 3000);

/* Phones: when another app comes to the front, save, sync and cover the note so the app
 * switcher's snapshot shows no content; on return, uncover (the backend has already locked
 * if the vault was idle too long) and sync. */
function cover(on) { document.documentElement.classList.toggle('covered', on); }
async function leaving() {
  cover(true); S.away = true;
  if (S.view !== 'main') return;
  await flush();
  if (S.sync && S.set.auto_sync) doSync(true);
}
function back() {
  cover(false); S.away = false;
  const bio = S.pendingBio; S.pendingBio = null; if (bio) bio();   // Face ID waits until the app is in front
  if (S.view === 'main' && S.sync && S.set.auto_sync) doSync(true);
}
/* Phones: the formatting bar and sheets ride on the keyboard. --kb is how
 * much of the screen the keyboard covers (iOS keeps the page full height under it). */
const root = document.documentElement;
if (window.visualViewport) {
  const vv = window.visualViewport;
  const kb = () => root.style.setProperty('--kb', Math.max(0, Math.round(window.innerHeight - vv.height - vv.offsetTop)) + 'px');
  vv.addEventListener('resize', kb); vv.addEventListener('scroll', kb);
  // A fold or rotation resizes the whole window, and iOS may settle the keyboard after it
  // without a viewport event: measure again then, and once more when it has settled.
  window.addEventListener('resize', () => { kb(); requestAnimationFrame(kb); setTimeout(kb, 400); });
}
/* The paragraph being edited is as tall as its text; a new width (a fold, a rotation, a resized
 * window) rewraps it, so measure it again. */
window.addEventListener('resize', () => document.querySelectorAll('textarea.lped').forEach((t) => {
  const ta = /** @type {HTMLTextAreaElement} */ (t); ta.style.height = 'auto'; ta.style.height = ta.scrollHeight + 'px';
}));
const writing = () => !!(/** @type {Element | null} */ (document.activeElement))?.closest?.('.doc textarea');
document.addEventListener('focusin', () => root.classList.toggle('typing', writing()));
// `blur` while capturing: the phone editor removes a block's field as it loses focus, and a
// detached field's `focusout` never reaches the document
document.addEventListener('blur', () => setTimeout(() => root.classList.toggle('typing', writing()), 0), true);
/* Phones: Android's Back closes what is on top (a menu, a dialog, the sidebar, the block being
 * edited) before it leaves the app. The app shell goes back in the page's history while it has
 * any, so one history entry is kept while something is open; no extra permission is needed. */
const layerOpen = () => !!(document.querySelector('.menu,.ov') || S.nav || document.querySelector('textarea.lped:focus'));
let armed = false; let popping = false;
function syncBack() {
  if (!S.mobile || popping) return;
  const open = layerOpen();
  if (open && !armed) { history.pushState({ layer: 1 }, ''); armed = true; }
  else if (!open && armed) { armed = false; popping = true; history.back(); }
}
window.addEventListener('popstate', () => {
  if (popping) { popping = false; return; }
  armed = false;
  const top = document.querySelector('.menu') || [...document.querySelectorAll('.ov')].pop();
  if (top?.classList.contains('menu')) closeMenus();
  else if (top) { top.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); if (top.isConnected) top.remove(); }
  else if (S.nav) setNav(false);
  else /** @type {HTMLElement | null} */ (document.querySelector('textarea.lped:focus'))?.blur();
  setTimeout(syncBack, 0);                         // something else still open: Back again closes it
});
new MutationObserver(() => setTimeout(syncBack, 0)).observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['class'] });
document.addEventListener('focusin', () => setTimeout(syncBack, 0));

document.addEventListener('visibilitychange', () => { if (S.mobile) { if (document.hidden) cover(true); else cover(false); } });

(async () => {
  try {
    await route();
  } catch (e) { clear($app); $app.append(h('div', { class: 'empty' }, tr('Could not start.'))); }
})();
