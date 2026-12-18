/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: state, DOM helpers, messages, theme and the command call every module uses. */
/* Shared by the desktop and phone apps (and the test host). No HTML-string injection anywhere:
 * every node is built with createElement / textContent. */
import { tr } from './i18n.js';

export const api = window.CAN.call;
export const $app = document.getElementById('app');
export const MIN_PW = 15;
export const S = { tree: null, sel: null, note: null, open: new Set(), preview: false, q: '', nav: false,
            sync: null, syncLabel: '', canPick: false, canPickFile: false, deviceQuick: false, deviceQuickKind: '', inkText: false, mobile: false, idle: 300, quick: false, theme: 'dark', vaultCustom: false, vaultLabel: '',
            set: { auto_sync: true, sync_interval: 60, live_preview: true, toolbar: true, daily_note: true, start_note: 'blank', auto_lock: 300, leave_lock: -1 }, away: false, pendingBio: null,
            timer: null, dirty: false, view: '', syncing: false, syncTimer: null, lastEdit: 0,
            side: 'tree', tag: '', blobs: new Map() };

/* Large logo (icon followed by the name) for the lock screens; a light and a dark variant. */
export const brand = () => h('div', { class: 'logo', role: 'img', 'aria-label': 'CtrlAltNotes' },
  h('img', { class: 'logo-l', src: 'logo.svg', alt: '' }), h('img', { class: 'logo-d', src: 'logo-dark.svg', alt: '' }));

export function h(tag, props, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (k === 'class') e.className = v; else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v === true) e.setAttribute(k, ''); else if (v !== false && v != null) e.setAttribute(k, v);
  }
  for (const c of kids.flat()) if (c != null) e.append(c);
  return e;
}
export const clear = (n) => { while (n.firstChild) n.removeChild(n.firstChild); };
// Messages stack in one place, newest at the bottom, so two at once never overlap.
export function toastBox() {
  let box = document.getElementById('toasts');
  if (!box) { box = h('div', { id: 'toasts', class: 'toasts' }); document.body.append(box); }
  return box;
}
export function showToast(t, ms) { const box = toastBox(); box.append(t); while (box.children.length > 3) box.firstChild.remove(); setTimeout(() => t.remove(), ms); }
export function toast(msg) { showToast(h('div', { class: 'toast', role: 'status' }, msg), 3200); }

/* ---------- theme (dark | light | system); dark is the default ---------- */
/* A function, so the labels follow the language chosen after start-up. */
export const THEMES = () => [['dark', tr('Dark')], ['light', tr('Light')], ['system', tr('Match system')]];
export function applyTheme(t) {
  if (!THEMES().some(([v]) => v === t)) t = 'dark';
  S.theme = t; document.documentElement.setAttribute('data-theme', t);
  try { localStorage.setItem('can.theme', t); } catch (_) { /* storage unavailable */ }
}

/* What a "locked" answer does: show the unlock screen (set by main.js, so this module
 * imports nothing and is always evaluated first). */
let onLocked = () => {};
export function setOnLocked(f) { onLocked = f; }

/* Every call goes through here: a "locked" answer always returns the user to the unlock screen. */
export async function A(cmd, args) {
  try { return await api(cmd, args); }
  catch (e) { if (e.code === 'locked') { wipe(); onLocked(); } throw e; }
}
/* The phone's own name for its biometric (Apple's are names, not translated). */
export const bioLabel = () => ({ face: 'Face ID', touch: 'Touch ID' })[S.deviceQuickKind] || tr('Fingerprint');
export const bioUnlock = () => (S.deviceQuickKind === 'face' || S.deviceQuickKind === 'touch'
  ? tr('Unlock with {name}', { name: bioLabel() }) : tr('Unlock with fingerprint'));

export function wipe() {            // drop decrypted content from the DOM and from memory
  clearTimeout(S.timer); clearInterval(S.syncTimer); S.dirty = false;
  S.note = null; S.tree = null; S.sel = null; S.preview = false; S.q = ''; S.side = 'tree'; S.tag = '';
  for (const u of S.blobs.values()) URL.revokeObjectURL(u);      // decrypted images leave memory too
  S.blobs.clear();
  document.querySelectorAll('.ov,.menu,.toast').forEach((n) => n.remove());
  clear($app);
}
