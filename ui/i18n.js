/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: interface text. Every visible string goes through tr(). The English text is its
 * own key, so the code stays readable and a string with no translation still shows in English.
 * A translation is a table from English to the other language (template: docs/translations/),
 * set as window.CANStrings by a script that runs before the modules; there is none yet.
 * `{name}` in a string is filled from `vars`. The result is always plain text: the interface puts
 * it in the page with textContent, never as HTML, so a translation cannot add markup or code. */

/**
 * @param {string} text the English text
 * @param {Record<string, string | number>} [vars] values for `{name}` placeholders
 * @returns {string}
 */
export function tr(text, vars) {
  const table = window.CANStrings;
  const own = table && Object.hasOwn(table, text) ? table[text] : null;
  let s = typeof own === 'string' && own ? own : text;
  if (vars) s = s.replace(/\{(\w+)\}/g, (m, k) => (Object.hasOwn(vars, k) ? String(vars[k]) : m));
  return s;
}
