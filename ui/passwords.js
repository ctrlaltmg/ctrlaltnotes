/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: password strength and generation, new-password fields. */
import { MIN_PW, S, h, toast } from './core.js';
import { tr } from './i18n.js';

/* ---------- passwords ---------- */
export const chars = (s) => Array.from(s.normalize('NFKC')).length;
export function strength(pw) {
  const n = chars(pw); const classes = [/[a-z]/, /[A-Z]/, /[0-9]/, /[^A-Za-z0-9]/].filter((r) => r.test(pw)).length;
  const score = Math.min(1, (Math.min(n, 30) / 30) * 0.8 + classes * 0.05);
  return n < MIN_PW ? Math.min(score, 0.35) : Math.max(score, 0.6);
}
export const ALPHA = 'abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789-_.!?';   // no look-alikes
export function generate(len) {   // uniform rejection sampling over a CSPRNG
  const out = []; const lim = 256 - (256 % ALPHA.length);
  while (out.length < len) { for (const b of crypto.getRandomValues(new Uint8Array(len * 2))) { if (b < lim && out.length < len) out.push(ALPHA[b % ALPHA.length]); } }
  return out.join('');
}
/* A "new password" form block shared by create + change-password: two fields, meter, generator. */
export function newPasswordFields(onChange) {
  const pw = h('input', { type: 'password', autocomplete: 'new-password', placeholder: tr('Choose a password ({n}+ characters)', { n: MIN_PW }), 'aria-label': tr('New password'), autofocus: !S.mobile });
  const pw2 = h('input', { type: 'password', autocomplete: 'new-password', placeholder: tr('Repeat password'), 'aria-label': tr('Repeat password') });
  const bar = h('i'); const meter = h('div', { class: 'meter' }, bar);
  const hint = h('div', { class: 'hint' });
  const show = h('button', { type: 'button', class: 'mini' }, tr('Show'));
  const gen = h('button', { type: 'button', class: 'mini' }, tr('Generate'));
  const state = { valid: false };
  const check = () => {
    const n = chars(pw.value), same = pw.value === pw2.value && pw2.value.length > 0;
    bar.style.width = Math.round(strength(pw.value) * 100) + '%'; meter.classList.toggle('ok', n >= MIN_PW);
    hint.textContent = !pw.value ? tr('Length matters most: use a passphrase of several unrelated words. Spaces and any language are fine.')
      : n < MIN_PW ? tr('{n} more character(s) needed.', { n: MIN_PW - n }) : (pw2.value && !same ? tr('Passwords do not match.') : tr('Long enough. Very common phrases are rejected.'));
    state.valid = n >= MIN_PW && same; onChange(state.valid);
  };
  show.addEventListener('click', () => { const t = pw.type === 'password' ? 'text' : 'password'; pw.type = t; pw2.type = t; show.textContent = t === 'text' ? tr('Hide') : tr('Show'); });
  gen.addEventListener('click', () => { const g = generate(22); pw.value = g; pw2.value = g; pw.type = 'text'; pw2.type = 'text'; show.textContent = tr('Hide'); check(); toast(tr('Generated. Save it in a password manager before continuing.')); });
  pw.addEventListener('input', check); pw2.addEventListener('input', check);
  const node = h('div', { class: 'pwfields' }, pw, pw2, meter, hint, h('div', { class: 'row2' }, show, gen));
  return { node, pw, pw2, state, focus: () => pw.focus(), reset: () => { pw.value = ''; pw2.value = ''; check(); } };
}
