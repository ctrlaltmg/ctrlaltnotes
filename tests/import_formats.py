# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Import from other notes apps, end to end: realistic sample exports of each app go through the
real UI and the real server; the result is checked inside the vault. Also hostile archives.

Run:  cargo build -p ctrlaltnotes-test-host && python3 tests/import_formats.py target/debug/ctrlaltnotes-test-host
"""
import base64, binascii, hashlib, io, json, os, re, struct, subprocess, sys, tempfile, zipfile, zlib
from playwright.sync_api import sync_playwright, expect

BIN = sys.argv[1]
PW = "Tangerine Lantern Walrus Quartz 92"
tmp = tempfile.mkdtemp()
proc = subprocess.Popen([BIN, "--vault", tmp + "/vault"], stdout=subprocess.PIPE, text=True,
                        env={**os.environ, "CTRLALTNOTES_TEST_HOST": "1"})
url = None
for line in proc.stdout:
    m = re.search(r"(http://localhost:\d+/#[0-9a-f]{64})", line)
    if m:
        url = m.group(1); break
ok = []
def check(name, cond=True):
    assert cond, name
    ok.append(name); print("ok -", name)

def png(text=b"GPS 51.5N"):
    c = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", binascii.crc32(t + d) & 0xffffffff)
    raw = b"".join(b"\x00" + b"\x10\x80\xf0" * 2 for _ in range(2))
    return b"\x89PNG\r\n\x1a\n" + c(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0)) + c(b"tEXt", b"Comment\x00" + text) + c(b"IDAT", zlib.compress(raw)) + c(b"IEND", b"")

def zipped(files, nested=None):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(name, data)
        for name, data in (nested or {}).items():
            z.writestr(name, data)
    return buf.getvalue()

def f(name, data, mime="application/octet-stream"):
    return {"name": name, "mimeType": mime, "buffer": data if isinstance(data, bytes) else data.encode()}

NID = "0123456789abcdef0123456789abcdef"
PIC = png()
SAMPLES = {
    "Notion": [f("Export-1.zip", zipped({
        f"Projects {NID}/Roadmap {NID}.md": f"# Roadmap\n\nCosts are in [Budget](Budget%20{NID}.md).\n\n![chart](Roadmap%20{NID}/chart.png)",
        f"Projects {NID}/Roadmap {NID}/chart.png": PIC,
        f"Projects {NID}/Tasks {NID}.csv": "Name,Status\nA,Done",
    }, nested={"Part-2.zip": zipped({f"Projects {NID}/Budget {NID}.md": "# Budget\n\n1000 EUR #money"})}))],
    "Evernote": None,   # built below (needs the resource hash)
    "Google Keep": [f("takeout.zip", zipped({
        "Takeout/Keep/Groceries.json": json.dumps({"title": "Groceries", "textContent": "", "listContent": [{"text": "eggs", "isChecked": True}, {"text": "milk", "isChecked": False}],
                                                 "labels": [{"name": "home"}], "attachments": [{"filePath": "photo.png", "mimetype": "image/png"}], "isTrashed": False}),
        "Takeout/Keep/Groceries.html": "<html><body>Groceries duplicate</body></html>",
        "Takeout/Keep/photo.png": PIC,
        "Takeout/Keep/Old.json": json.dumps({"title": "Old", "textContent": "gone", "isTrashed": True}),
    }))],
    "Obsidian": [f("MyVault.zip", zipped({
        "MyVault/.obsidian/workspace.json": "{}",
        "MyVault/Daily/2026-01-01.md": "---\ntags: [journal]\n---\nMet [[People/Ana]] today ![[selfie.png|200]] and see [the plan](../Plans/Plan%20A.md)",
        "MyVault/People/Ana.md": "Ana's page",
        "MyVault/Plans/Plan A.md": "the plan",
        "MyVault/attachments/selfie.png": PIC,
    }))],
    "Day One": [f("dayone.zip", zipped({
        "Journal.json": json.dumps({"metadata": {"version": "1.0"}, "entries": [{"uuid": "E1", "creationDate": "2026-02-03T08:00:00Z", "text": "# Morning walk\n\nSunny ![](dayone-moment://P1)",
                                     "tags": ["walks"], "photos": [{"identifier": "P1", "md5": "abc123", "type": "jpeg"}]}]}),
        "photos/abc123.jpeg": PIC,
    }))],
    "Bear": [f("Bear.bear2bk", zipped({
        "Bear/Recipe.textbundle/text.md": "# Recipe\n\nFlour ![](assets/cake.png) #baking",
        "Bear/Recipe.textbundle/info.json": json.dumps({"type": "net.daringfireball.markdown"}),
        "Bear/Recipe.textbundle/assets/cake.png": PIC,
    }))],
    "Simplenote": [f("notes.zip", zipped({
        "source/notes.json": json.dumps({"activeNotes": [{"content": "Shopping list\nbread", "tags": ["home"]}], "trashedNotes": []}),
        "notes/Shopping list.txt": "Shopping list\nbread",
    }))],
    "Standard Notes": [f("sn-backup.zip", zipped({
        "Standard Notes Backup and Import File.txt": json.dumps({"items": [{"content_type": "Note", "content": {"title": "SN note", "text": "from **Standard Notes**"}}]}),
    }))],
    "Drafts": [f("drafts.json", json.dumps([{"content": "Idea\nwrite more", "tags": ["inbox"]}]))],
    "Zoho / HTML": [f("Notebook.html", "<html><head><title>Zoho page</title><script>window.__ran=1</script></head><body><h1>Zoho page</h1><h2>Part <b>two</b></h2><p>A <b>bold</b> <a href='javascript:alert(1)'>bad</a> <a href='https://example.com'>good</a></p>"
                     "<ul><li>one</li><li>two<ul><li>deep</li></ul></li></ul><table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>"
                     "<img src='data:image/png;base64," + base64.b64encode(PIC).decode() + "'><img src='https://tracker.example/p.gif'><img src='x' onerror='window.__ran=2'></body></html>", "text/html")],
    "OneNote (via exporter)": [f("onenote.zip", zipped({"Notebook/Section/Meeting.md": "# Meeting\n\n- [ ] follow up\n\n![](resources/board.png)", "Notebook/Section/resources/board.png": PIC}))],
}
ENML = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE en-note SYSTEM \"http://xml.evernote.com/pub/enml2.dtd\">"
        "<en-note><h2>Before <i>we</i> go</h2><div>Packing <b>list</b></div><div><en-todo checked=\"true\"/>passport</div><div><en-todo/>charger</div>"
        "<en-media hash=\"" + hashlib.md5(PIC).hexdigest() + "\" type=\"image/png\"/><script>window.__ran=3</script></en-note>")
ENEX = ("<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE en-export SYSTEM \"http://xml.evernote.com/pub/evernote-export4.dtd\">"
        "<en-export><note><title>Trip to Lisbon</title><content><![CDATA[" + ENML + "]]></content><tag>travel</tag><tag>2026 plans</tag>"
        "<resource><data encoding=\"base64\">" + base64.b64encode(PIC).decode() + "</data><mime>image/png</mime><resource-attributes><file-name>map.png</file-name></resource-attributes></resource>"
        "<resource><data encoding=\"base64\">" + base64.b64encode(b"%PDF-1.7 ticket").decode() + "</data><mime>application/pdf</mime><resource-attributes><file-name>ticket.pdf</file-name></resource-attributes></resource>"
        "</note><note><title>Second</title><content><![CDATA[<en-note>plain</en-note>]]></content></note></en-export>")
SAMPLES["Evernote"] = [f("Travel.enex", ENEX, "application/xml")]

def bomb():
    """A deflate entry that claims 10 bytes but unpacks to 50 MB."""
    data = zipped({"bomb.md": b"a" * (50 * 1024 * 1024)})
    i = data.rfind(b"PK\x01\x02")
    return data[:i + 24] + struct.pack("<I", 10) + data[i + 28:]

try:
    with sync_playwright() as p:
        b = p.chromium.launch()
        page = b.new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
        page.goto(url)
        page.get_by_role("button", name="Continue").click()      # first run: keep the system language
        page.get_by_label("New password").fill(PW); page.get_by_label("Repeat password").fill(PW)
        page.get_by_role("button", name="Create encrypted vault").click()
        page.get_by_label("I have saved my recovery key.").check(); page.get_by_role("button", name="Continue").click()
        expect(page.get_by_text("No notes yet.")).to_be_visible()
        call = lambda cmd, args={}: page.evaluate("([c, a]) => window.CAN.call(c, a)", [cmd, args])
        def note_by_title(t):
            hits = [n for n in call("search", {"query": t}) if n["title"] == t]
            assert hits, "no note titled %r" % t
            return call("get_note", {"id": hits[0]["id"]})
        def imp(files):
            page.get_by_role("button", name="Settings").click(); page.get_by_role("button", name="Import…").click()
            dlg = page.get_by_role("dialog", name="Import notes")
            dlg.locator("input[aria-label='Choose files to import']").set_input_files(files)
            expect(dlg.locator("[role=status]")).not_to_have_text(re.compile(r"Nothing chosen|Reading|…$"), timeout=20000)
            text = dlg.locator("[role=status]").inner_text() + " " + dlg.locator("ul").inner_text()
            dlg.get_by_role("button", name="Close import").click()
            return text

        # ---- each app
        r = imp(SAMPLES["Notion"])
        check("Notion: pages from a zip (and a zip inside it) are imported: %s" % r, "Imported 2 note(s) and 1 attachment(s)" in r)
        n = note_by_title("Roadmap")
        check("Notion: page ids are removed and links between pages become [[links]]", "[[Budget]]" in n["body"] and NID not in json.dumps(call("tree")))
        att = re.search(r"attachment:([0-9a-f]{32})", n["body"])
        check("Notion: the page's image is attached", att and call("get_attachment", {"id": att.group(1)})["mime"] == "image/png")
        check("Notion: database CSV files are skipped", "Skipped 1" in r)
        check("Notion: tags found in pages work", [x["title"] for x in call("tag_notes", {"tag": "money"})] == ["Budget"])

        r = imp(SAMPLES["Evernote"])
        check("Evernote: notes from .enex: %s" % r, "Imported 2 note(s) and 2 attachment(s)" in r)
        n = note_by_title("Trip to Lisbon")
        check("Evernote: checklists, formatting and tags come across", "- [x] passport" in n["body"] and "- [ ] charger" in n["body"] and "**list**" in n["body"] and "#travel" in n["body"] and "#2026-plans" in n["body"])
        check("Evernote: headings keep their text (regression: a heading became '## ## ## ...')", n["body"].startswith("## Before *we* go\n") and "## ##" not in n["body"])
        ids = re.findall(r"attachment:([0-9a-f]{32})", n["body"])
        kinds = sorted(call("get_attachment", {"id": i})["mime"] for i in ids)
        check("Evernote: the image is placed where it was, the PDF is attached too", kinds == ["application/pdf", "image/png"] and n["body"].index("attachment:") > n["body"].index("charger"))
        img = base64.urlsafe_b64decode(call("get_attachment", {"id": ids[0]})["data"] + "==")
        check("Evernote: image metadata is removed", b"GPS" not in img)

        r = imp(SAMPLES["Google Keep"])
        check("Google Keep: one note per note (the HTML copy and trashed notes are skipped): %s" % r, "Imported 1 note(s) and 1 attachment(s)" in r)
        n = note_by_title("Groceries")
        check("Google Keep: checklist, label and photo", "- [x] eggs" in n["body"] and "- [ ] milk" in n["body"] and "#home" in n["body"] and "attachment:" in n["body"])

        r = imp(SAMPLES["Obsidian"])
        check("Obsidian: the vault's notes (not its settings): %s" % r, "Imported 3 note(s) and 1 attachment(s)" in r)
        n = note_by_title("2026-01-01")
        check("Obsidian: ![[embeds]] become attachments, links to notes become [[links]], tags kept",
              "![selfie.png](attachment:" in n["body"] and "[[Plan A|the plan]]" in n["body"] and "[[People/Ana]]" in n["body"] and "#journal" in n["body"])
        top = [x for x in call("tree")["folders"] if x["name"].startswith("MyVault.zip (imported ")]
        check("Obsidian: the import folder is named after the export, and the vault's folders are kept", len(top) == 1 and [x["name"] for x in top[0]["folders"]] == ["MyVault"])

        r = imp(SAMPLES["Day One"])
        check("Day One: entries with photos: %s" % r, "Imported 1 note(s) and 1 attachment(s)" in r)
        n = note_by_title("2026-02-03 Morning walk")
        check("Day One: photo placed in the text, tags kept", "![](attachment:" in n["body"] and "#walks" in n["body"])

        r = imp(SAMPLES["Bear"])
        check("Bear: a .bear2bk backup with TextBundles: %s" % r, "Imported 1 note(s) and 1 attachment(s)" in r)
        check("Bear: the bundle becomes one note with its image", "attachment:" in note_by_title("Recipe")["body"])

        r = imp(SAMPLES["Simplenote"])
        check("Simplenote: each note once (not again from its .txt copy): %s" % r, "Imported 1 note(s)" in r)
        r = imp(SAMPLES["Standard Notes"])
        check("Standard Notes: decrypted backup in a zip: %s" % r, "Imported 1 note(s)" in r and "**Standard Notes**" in note_by_title("SN note")["body"])
        r = imp(SAMPLES["Drafts"])
        check("Drafts: JSON export: %s" % r, "Imported 1 note(s)" in r and "#inbox" in note_by_title("Idea")["body"])

        r = imp(SAMPLES["Zoho / HTML"])
        check("HTML: converted to Markdown, inline image kept: %s" % r, "Imported 1 note(s) and 1 attachment(s)" in r)
        n = note_by_title("Zoho page")["body"]
        check("HTML: headings, formatting, nested lists and tables", n.startswith("## Part **two**\n") and "# #" not in n and "**bold**" in n and "  - deep" in n and "| A | B |" in n and "[good](https://example.com)" in n)
        check("HTML: scripts never run, javascript: links and remote images are dropped",
              page.evaluate("window.__ran") is None and "javascript" not in n and "tracker.example" not in n)

        r = imp(SAMPLES["OneNote (via exporter)"])
        check("OneNote via a Markdown exporter, with its images: %s" % r, "Imported 1 note(s) and 1 attachment(s)" in r)

        # ---- hostile archives
        r = imp([f("bomb.zip", bomb())])
        check("a zip bomb stops at the size the zip claims, and only that file is skipped: %s" % r, "bomb.md: a file in the zip is larger than it claims" in r and "Skipped 1" in r)
        z64 = bytearray(zipped({"a.md": "x"})); i = z64.rfind(b"PK\x05\x06"); z64[i + 10:i + 12] = b"\xff\xff"
        r = imp([f("big.zip", bytes(z64))])
        check("ZIP64 archives get a clear message", "ZIP64" in r)
        r = imp([f("evil.zip", zipped({"../../../etc/escape.md": "x", "/abs/path.md": "y", "ok/.hidden/x.md": "z"}))])
        check("paths that climb out (../) or are hidden are skipped; an absolute path is only a label: %s" % r, "Imported 1 note(s)" in r and not os.path.exists(os.path.join(tmp, "etc")) and not os.path.exists("/abs"))
        r = imp([f("not-a-zip.zip", b"PK\x03\x04garbage")])
        check("a broken zip gives a message instead of breaking the app: %s" % r, "not a readable zip" in r)
        before = len(errors)
        r = imp([f("broken.enex", "<en-export><note><title>x</title")])
        check("a broken .enex gives a message", "not a readable Evernote file" in r)
        # Chromium styles its XML error document inline; the CSP blocks that (as it should)
        extra = errors[before:]
        check("the only console noise from a broken .enex is the CSP blocking inline styles", all("inline style" in e for e in extra))
        del errors[before:]

        # ---- privacy
        leaks = [n for n in os.listdir(tmp + "/vault/objects") if any(s in open(os.path.join(tmp, "vault/objects", n), "rb").read() for s in (b"Lisbon", b"selfie", b"GPS", b"Roadmap"))]
        check("nothing imported reaches the disk unencrypted", not leaks)
        real = [e for e in errors if "Failed to load resource" not in e]
        check("no script errors: %r" % real, not real)
        b.close()
    print(f"\n{len(ok)} import checks passed")
finally:
    proc.terminate()
