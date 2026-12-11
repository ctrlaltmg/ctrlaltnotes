# Translating the interface

Every piece of text the interface shows goes through `tr('English text')` (`ui/i18n.js`). The
English text is its own key: code stays readable, and a string with no translation shows in
English.

Shipped: English, Portuguese (European), Spanish, French and German, in `ui/lang/<code>.js`.
By default the app uses the operating system's language (the browser's in the web version), and
English when it has no translation for it. Settings → Appearance → Language picks another; the
choice is stored app-wide, next to the theme.

`template.json` lists every string, each with an empty translation. It is generated from the code
(`python3 scripts/ui-strings.py --write`), and `scripts/check.sh` and CI fail when it is out of
date, or when a translation has a key that is not an interface string, different `{placeholders}`,
or drops the word `DELETE` (what the user types to confirm). Strings missing from a translation are
listed and shown in English.

## Rules for translations

* Keep each `{name}` placeholder; it is replaced by a number, a title or a place. Its position in
  the sentence can change.
* A key ending in `|something` (for example `Archive|the view`) is the same English word used in
  a different sense; the part after `|` is only a hint for translators.
* Keep `DELETE` as it is in the two delete confirmations: the app checks for that word.
* A value is plain text. The interface inserts it with `textContent`, never as HTML, so markup in a
  translation is shown as written and cannot run.

Not translated, on purpose: the names of the `Templates` and `Daily notes` folders (the app finds
them by name), and text the editor inserts into notes (table and chart examples).

## Adding a language

1. Copy `template.json` into `ui/lang/<code>.js` as `export default { ... };` (with the two SPDX
   lines and a comment, like the others) and fill in the values.
2. Import it in `ui/i18n.js` (`TABLES`, and `LANGUAGES` with its name in that language).
3. Add the code to `LANGUAGES` in `crates/service/src/lib.rs` and the file to `STATIC_FILES` in
   `crates/test-host/src/lib.rs` (a test fails if a file in `ui/lang/` is not served).
