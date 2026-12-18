---
title: Drawing and handwriting
description: Drawings in notes on phones, tablets and computers, how they are stored and exported, and handwriting to text on the device only.
order: 23
---
# Drawing and handwriting

A note can hold drawings. They are made with a finger, a pen (Apple Pencil, an Android stylus, a
pen tablet on a computer) or a mouse, and they look the same on every device: the strokes are
kept exactly as drawn, not as a picture. On iPhone and iPad, handwriting in a drawing can be turned
into text, on the device.

## Using it

* **Add a drawing**: the pencil-and-line button. On phones it is the first button of the bar on the
  keyboard (tap into the note to show it); on computers it is in the toolbar after Math. The drawing
  goes below the line being written, with a blank line before and after it.
* **Draw**: pen, eraser (removes whole strokes it touches), select (drag a box around strokes),
  five colours, three widths, undo and redo (also `Ctrl/Cmd+Z`, `Shift+Ctrl/Cmd+Z`), **Done**.
  Escape, and Back on Android, close the drawing and keep it.
* **Edit later**: tap or click a drawing in the note (live preview on phones, the preview beside the
  Markdown on computers; Enter when it has the keyboard focus). The Preview button, the trash and a
  saved version show drawings without opening them.
* **Remove**: a drawing closed with nothing in it is removed from the note. On computers its
  ` ```drawing ` block can also be deleted in the Markdown.
* **Pen and palm**: a pen's pressure sets the line's width. Once a pen has been used on the device,
  a finger on the drawing is taken as a resting palm and draws nothing.
* **Convert to text** (iPhone and iPad): select some strokes, or none for the whole drawing, and
  choose Convert to text. The recognised text is shown to check and correct, then added as a
  paragraph below the drawing. The drawing stays. Each handwritten line stays a line: lines are
  joined with Markdown hard line breaks (a backslash at the end of the line), so a poem or a list
  written by hand keeps its shape.

A new drawing is taller than wide on a phone held upright (1000 × 1300 units) and wider than tall
elsewhere (1000 × 650). The size is kept, so a drawing has the same proportions on every screen; the
editor shows it as large as it fits.

## Storage

A drawing is a fenced block in the note's own Markdown:

````text
```drawing
v1 1000 650 3fa2c1d0
k 6 p FChkCgoU
b 3 - AgIEBA
```
````

The first line is the format version, the width and height in drawing units and the drawing's
random id (it tells two drawings in one note apart). Each further line is a stroke: its colour (`k`
ink, `b` blue, `r` red, `g` green, `o` orange), its width, `p` when it has pen pressure or `-`, and
its points: base64url of zigzag varints, the first point and then each point's change from the one
before, as x, y (whole units) and, with pressure, 0 to 100. A line holds at most 2000 characters of
points; `+ <data>` lines continue a long stroke. The format is read by `ui/ink.js` and
`crates/core/src/ink.rs`.

Because a drawing is part of the note's text, it is **encrypted, saved in versions, synced and
locked with the note** exactly like the rest of it: there is no separate file, nothing new on disk
and no change to the vault format. A drawing changed on two devices before they sync makes a
conflict copy of the note, like any other edit. Bounds: 5000 strokes, 20 000 points and
200 000 characters per drawing (the editor says when a drawing is full); a stroke of 10 000 points.
A block that cannot be read shows a message instead of breaking the note.

Colours come from CSS classes, so black ink is white in the dark theme. The same path data draws the
editor's canvas (`Path2D`) and the preview's SVG (`createElementNS`, no HTML strings, no inline
styles).

**Search** skips the strokes' encoded points (`ink::searchable`), so a search never matches them;
`#tags` and `[[links]]` were already not read inside fenced blocks.

## Export

Markdown export (the folder export on computers, the download in the web version) writes each
drawing as an SVG file, `Drawing 1.svg`, `Drawing 2.svg` …, in the note's `<note> files` folder,
and puts an image link where the block was:

```markdown
![Drawing](My%20note%20files/Drawing%201.svg)
```

Obsidian and other Markdown apps show the drawing. The SVG uses the light theme's colours on a
white background and keeps the block's text in its `<metadata>`, so nothing of the drawing is lost.
Like every export, the files are **not encrypted**.

## Handwriting to text

Recognition runs **on the device only**. Nothing is sent anywhere, there is no cloud OCR, and no
model is downloaded.

* **iPhone and iPad**: the page draws the selected strokes black on white into a PNG (in memory)
  and calls `recognize_ink`. The picture is scaled so that a typical stroke is about 70 pixels
  across, with lines at least 3 pixels wide, whatever size the user wrote at: drawn large with a
  thin pen, Vision reads nothing (`picture()` in `ui/draw.js`). The app's Rust side answers it (`app/src/phone.rs`, only while the
  vault is open) through the app's own plugin, which runs Apple Vision's
  `VNRecognizeTextRequest` at the `.accurate` level (the one that reads handwriting) with language
  correction, the interface's language first and English second. Vision's text recognition is part
  of iOS and works offline. The picture is not stored. `status` reports `ink_text: true`.
* **Android**: not offered, and the button is hidden. The only on-device handwriting recognizer
  is Google's ML Kit Digital Ink Recognition. Its language models are downloaded from Google's
  servers, and ML Kit's terms say its APIs send metrics about their performance and use to Google
  and may contact Google's servers for updates. Asking consent for the model download would still
  leave those reports, which breaks the rule that nothing leaves the device but encrypted sync. Drawing itself
  works fully on Android phones and tablets.
* **Computers** (Windows, macOS, Linux): drawing works with a mouse, a trackpad or a pen tablet, and
  the results are the same as on a phone. Convert to text is not offered yet. macOS has the same
  Vision framework, but calling it from the app's Rust code needs `unsafe` code, which this
  repository forbids (`unsafe_code = "forbid"`); a small Swift helper, as on iOS, is the way to add
  it later. Windows and Linux have no built-in handwriting recognizer the app could rely on.

The service itself never recognises anything: `recognize_ink` is refused there with
`handwriting recognition is not available on this device`, and `status` has `ink_text: false`.
