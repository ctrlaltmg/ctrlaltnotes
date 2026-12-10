# Translating the interface

Every piece of text the interface shows goes through `tr('English text')` (`ui/i18n.js`). The
English text is its own key: code stays readable, and a string with no translation shows in
English.

`template.json` lists every string, each with an empty translation. It is generated from the code
(`python3 scripts/ui-strings.py --write`), and `scripts/check.sh` and CI fail when it is out of date.

To translate, copy `template.json` to `<language>.json` (for example `pt.json`) and fill in the
values:

* Keep each `{name}` placeholder; it is replaced by a number, a title or a place. Its position in
  the sentence can change.
* Leave a value empty to keep the English text.
* A value is plain text. The interface inserts it with `textContent`, never as HTML, so markup in a
  translation is shown as written and cannot run.

Not translated, on purpose: the names of the `Templates` and `Daily notes` folders (the app finds
them by name), and text the editor inserts into notes (table and chart examples).

The app does not load translations yet. When it does, a translation becomes `window.CANStrings`
before the interface modules run.
