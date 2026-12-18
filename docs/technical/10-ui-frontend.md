---
title: Front end
description: The vanilla-JS UI, the Markdown renderer and the rules that keep it XSS-safe.
order: 10
---
# Front end

`ui/` has no framework and no build step: `index.html`, `app.css`, six classic scripts loaded in order (`viz.js` for charts, flowcharts and math; `ink.js`, the ` ```drawing ` format and its SVG, see [Drawing](23-drawing.md); `md.js`; `import.js`, reading exports of other apps, see [Note features](20-note-features.md#import); `api.js`; `quick.js`), then the interface itself as ES modules starting at `main.js`:

| Module | What it holds |
|---|---|
| `core.js` | State, `h()` (builds DOM nodes), messages, theme, `A()` (every service call). Imports nothing, so it is always evaluated first |
| `i18n.js` | `tr()`, the interface text and the language choice (see [Interface text](#interface-text)); tables in `lang/` |
| `passwords.js` | Password strength and generation, the new-password fields |
| `screens.js` | First run, recovery key, joining, unlock, the main screen |
| `sidebar.js` | Tree, tags, archive, trash, drag and drop, the phone drawer |
| `menus.js` | Context menus, dialogs, pin / trash / restore / move / new |
| `settings.js` | Settings, password and key changes, export |
| `editor.js` | Editor, toolbar, preview, saving, titles and `[[links]]` |
| `attachments.js` | Attachments (decrypted only into memory) and note passwords |
| `draw.js` | The drawing editor (pen with pressure, eraser, select, undo), drawings in the preview, handwriting to text |
| `live.js` | The phones' live-preview editor |
| `extras.js` | History, templates and the daily note, quick switcher, graph, import |
| `main.js` | Sync, activity and idle lock, long press, start-up |

Modules import each other in a cycle (the screens call the menus, the menus redraw the screens), which ES modules allow because no module calls another while it is being evaluated. `core.js` stays out of the cycle: what a "locked" answer does is set by `main.js` (`setOnLocked`).

**Type checking.** `tools/ui-check` runs the TypeScript compiler over the plain JavaScript (`checkJs`, JSDoc types, nothing is built or shipped). It finds a name used but not imported, a property that does not exist, an unused import. It is pinned (TypeScript 6.0.3, no dependencies, installed from its lockfile with `--ignore-scripts`) and runs in `scripts/check.sh` and CI. It found the two missing imports of the module split before any test did.

## Rules

1. **No HTML strings.** Every node is made with `createElement` / `textContent`. The `innerHTML` and `eval` strings must not appear (a test greps the served files).
2. **No inline script or style**, so the strict CSP holds.
3. **No remote resources.** No fonts, images or scripts from other origins.
4. The page never holds a file path.

## Interface text

Every string the interface shows goes through `tr('English text', { name: value })` in `i18n.js`. The English text is the key; `{name}` placeholders take numbers, titles and places, so a translation can put them anywhere in its sentence. `scripts/ui-strings.py` lists every string into `docs/translations/template.json` and fails the gate when the list is out of date or a `tr()` call has no plain string. A translation is plain text inserted with `textContent`, so it cannot add markup. The app ships English, Portuguese, Spanish, French and German (`ui/lang/`). It follows the system language by default (`navigator.languages`, English when there is no translation); Settings → Appearance → **Language** picks one, stored app-wide by the service (`set_language`) and cached in `localStorage` so the lock screen is already in that language. Changing it redraws the whole interface at once. See `docs/translations/README.md`.

## Phones and touch screens

Below 720 px the sidebar is a drawer (**Menu** opens it, tapping beside it or opening a note closes it), the formatting toolbar is one line that scrolls sideways, and fields use 16 px text (smaller text makes iOS zoom into the field). On touch screens buttons and rows are at least 40 px high and the per-row **…** buttons are always visible (there is no hover). A **long press** (half a second without moving) opens the menu a right-click would: Android does this itself, iOS does not; whichever comes first wins and the tap that ends the press is dropped. A **New** button in the sidebar footer offers what right-clicking the sidebar does. The page keeps clear of the notch and the home bar (`viewport-fit=cover` and `env(safe-area-inset-*)`, all 0 on a computer).

## Markdown renderer (`md.js`)

* Block elements: headings, paragraphs, lists (ordered, unordered, task lists), quotes, fenced code, tables, rules.
* Inline: `**bold**`, `*italic*`, `__bold__`, `_italic_`, `~~strike~~`, `` `code` ``, `++underline++`, `==highlight==`, links.
* Links only for `http:`, `https:`, `mailto:`; a `mailto:` query (cc, bcc, body) is stripped. Remote and `data:` images are never loaded; they are shown as links.
* Extras: `#tags` (chips), `[[links]]`, `![](attachment:<id>)` images, ` ```chart ` / ` ```flow ` blocks and `$math$` / `$$` blocks (via `viz.js`), ` ```drawing ` blocks (via `ink.js`). What a tag, link, attachment or drawing does is passed in by `editor.js` as `renderMarkdown(text, {image, attachment, tag, wikilink, drawing})`; without it they are plain marked text, so `md.js` can never fetch anything by itself. See [Note features](20-note-features.md).
* **Work limits**: input shortened above 500,000 characters; lines are hard-wrapped at 4,000; inline text is processed in chunks of 2,000; a per-render regex budget; blockquote depth ≤ 8; tables ≤ 100 columns. This stopped the regular-expression and stack attacks found in the [pentest](14-pentest-report.md).

## Editor

* **Live preview** (default): a side-by-side editor. `.split` holds the Markdown `textarea.ed` on the left and `#preview` on the right; the preview is re-rendered with `renderMarkdown` on every input (DOM nodes only, no HTML strings).
* **Phones, live preview** (`ui/live.js`), in the manner of Obsidian: the note is shown formatted, cut into blocks at blank lines outside fenced code. Tapping a block replaces only that block with a `textarea.lped` holding its Markdown, with the caret near the tapped word; leaving it formats it again. The blocks are joined back line for line, so the text is never rebuilt or reformatted. Tasks tick in place. The formatting bar sits on the keyboard while writing (`html.phone.typing`, `--kb` from `visualViewport`) and has Indent, Outdent and Done, since phones have no Tab key. The side-by-side editor is for computers only.
* **Live preview off**: only the textarea is shown.
* **Phones, sidebar gestures**: swipe right to open the drawer and left to close it; it follows the finger and settles on release (a quick flick is enough). Sideways-scrolling content, dialogs and text selection keep their own gestures.
* **Preview button** (`Ctrl/Cmd+E`): shows only the rendered note with a read-only title; **Edit** returns to the editor.
* **Layout**: the top bar has only **Preview** and **Settings** (plus the status text and, on narrow windows, a menu button). The sidebar has no Note/Folder buttons: right-clicking the sidebar offers New note / New folder. The footer holds the sidebar toggle (`Ctrl/Cmd+B`) and the centred **Lock** button.
* **Sidebar**: the logo keeps the initial 280 px width. The sidebar can be dragged (or resized with the arrow keys on the separator) from 280 px up to the larger of 280 px and a quarter of the window width, and can be collapsed to a thin strip holding the toggle. The state is kept in `localStorage` (`can.side`). Narrow windows (≤ 720 px) keep the overlay menu.
* **Drag and drop**: notes and folders use HTML5 drag and drop. Dropping on a folder moves the item inside; dropping on empty space moves it to the root. `canDrop` refuses a folder dropped on itself or on one of its descendants. The move uses the existing `move` call. The Tauri window sets `dragDropEnabled: false` so the webview receives these events.
* Toolbar actions and shortcuts insert Markdown at the selection of the editor, they do not create rich text.
* Autosave a moment after typing stops; failures are shown in the status line.
* **No scrollbars**: `scrollbar-width:none`, `::-webkit-scrollbar{display:none}`; wheel, trackpad, touch and keyboard still scroll, the caret is followed, and `overscroll-behavior: contain` stops at the ends.

* **Sidebar views** under the search box: **Today** (daily note), **Graph**, **Tags**, **Archive**, **Trash**. Favourites are listed above the tree; pinned and locked notes are marked.
* **Note bar** above the title: pin, favourite, and **⋯** (rename, archive, history, lock, move, trash). A locked note shows a password form instead of the editor; a note in the trash is read-only with **Restore**. Notes that link to the open note are listed under it.
* **Quick switcher**: `Ctrl/Cmd+O`.

## Screens

Create vault → recovery key → main. Unlock (password, recovery key, security key). Join existing vault (desktop). Settings, export and password dialogs are modal overlays. On the desktop, the create and unlock screens end with a low-contrast footer (`.vaultsw`): **Open a different vault folder…** and, for a chosen vault, its name and **Use the default vault**. After a switch the UI calls `status` and shows the create or unlock screen as appropriate.

## Branding

Lock screens show the large logo (icon, then the name) in a light and a dark variant. The sidebar shows the logo; collapsed, it shows the square app icon at the same position. Colours: accent `#2f5d50` (light) and `#7fb5a3` (dark).

## Theme

`<html data-theme>` is `dark` (default, set in `index.html`), `light` or `system`. `app.css` defines the dark tokens on `:root`, the light tokens under `[data-theme=light]`, and under `[data-theme=system]` inside `@media (prefers-color-scheme: light)`. Logo variants switch through the `--logo-l` / `--logo-d` custom properties. `theme.js` (loaded in `<head>`, external because the CSP forbids inline script) applies the last theme from `localStorage` (`can.theme`) before first paint; the backend value in `status.theme` is authoritative and re-applied on every status refresh.

## Idle behaviour

Calls to `status` and `sync_now{auto:true}` are marked as background and do not extend the idle timer; real user activity sends a throttled `touch`.
