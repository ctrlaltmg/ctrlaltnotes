/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: interface text. Every visible string goes through tr(). The English text is its
 * own key, so the code stays readable and a string with no translation shows in English.
 * Translations are in ui/lang/ (template: docs/translations/). A key may end in `|context` when
 * the same English word needs two translations (`Archive|the view` vs the action `Archive`); the
 * context is not shown. `{name}` in a string is filled from
 * `vars`. The result is always plain text: the interface puts it in the page with textContent,
 * never as HTML, so a translation cannot add markup or code. */
import de from './lang/de.js';
import es from './lang/es.js';
import fr from './lang/fr.js';
import pt from './lang/pt.js';

/** @type {Record<string, Record<string, string>>} */
const TABLES = { de, es, fr, pt };

/** The choices in Settings: each language in its own name. Keep in step with LANGUAGES in the service. */
export const LANGUAGES = [['en', 'English'], ['pt', 'Português'], ['es', 'Español'], ['fr', 'Français'], ['de', 'Deutsch']];

/** @type {Record<string, string> | null} */
let table = null;
let pref = 'system';

/** The language the operating system (or browser) asks for, if the app has it; English otherwise. */
export function systemLanguage() {
  const asked = (navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language || 'en']);
  for (const l of asked) {
    const code = String(l).toLowerCase().split('-')[0];
    if (code === 'en' || Object.hasOwn(TABLES, code)) return code;
  }
  return 'en';
}

/** Use `p`: 'system' or a code from LANGUAGES (anything else counts as 'system'). */
export function setLanguage(p) {
  pref = p === 'system' || LANGUAGES.some(([c]) => c === p) ? p : 'system';
  const code = pref === 'system' ? systemLanguage() : pref;
  table = code !== 'en' && Object.hasOwn(TABLES, code) ? TABLES[code] : null;
  document.documentElement.setAttribute('lang', code);
  try { localStorage.setItem('can.lang', pref); } catch (_) { /* storage unavailable */ }
}

/** The language in use now (the system one resolved). */
export const languageCode = () => (pref === 'system' ? systemLanguage() : pref);

/** The choice as stored: 'system' or a language code. */
export const languagePref = () => pref;

/**
 * @param {string} text the English text
 * @param {Record<string, string | number>} [vars] values for `{name}` placeholders
 * @returns {string}
 */
export function tr(text, vars) {
  const own = table && Object.hasOwn(table, text) ? table[text] : null;
  const bar = text.indexOf('|');
  let s = typeof own === 'string' && own ? own : bar > 0 ? text.slice(0, bar) : text;
  if (vars) s = s.replace(/\{(\w+)\}/g, (m, k) => (Object.hasOwn(vars, k) ? String(vars[k]) : m));
  return s;
}

// before anything is drawn: the last choice on this device (the service's copy follows in `status`)
let saved = 'system';
try { saved = localStorage.getItem('can.lang') || 'system'; } catch (_) { /* storage unavailable */ }
setLanguage(saved);
