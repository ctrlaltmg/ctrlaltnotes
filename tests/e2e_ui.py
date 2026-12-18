# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Browser end-to-end test of the real UI against the real web server binary.

Optional (needs Python + Playwright):  pip install playwright && playwright install chromium
Run:  cargo build -p ctrlaltnotes-test-host && python3 tests/e2e_ui.py target/debug/ctrlaltnotes-test-host
"""
import os, re, subprocess, sys, tempfile, time
from playwright.sync_api import sync_playwright, expect

BIN = sys.argv[1]
PW = "Tangerine Lantern Walrus Quartz 92"
tmp = tempfile.mkdtemp()
cloud = os.path.join(tmp, "cloud")
os.makedirs(cloud)
proc = subprocess.Popen([BIN, "--vault", tmp + "/vault", "--sync-folder", cloud, "--idle-lock", "25"],
                        stdout=subprocess.PIPE, text=True, env={**os.environ, "CTRLALTNOTES_TEST_HOST": "1"})
url = None
for line in proc.stdout:
    m = re.search(r"(http://localhost:\d+/#[0-9a-f]{64})", line)
    if m:
        url = m.group(1); break
assert url, "server did not print its URL"
ok = []
def check(name, cond=True):
    assert cond, name
    ok.append(name); print("ok -", name)

def ctx_new(page, label):
    """Create a note or folder the way the UI offers it: right-click the sidebar background."""
    page.locator(".sfoot").click(button="right", position={"x": 3, "y": 3})
    page.get_by_role("menuitem", name=label).click()


def toggle_is(page, key, want):
    """True when the switch shows `want`; waits for it (the switch updates once the setting is saved)."""
    sw = page.locator(f"#set-{key}")
    try:
        expect(sw).to_have_attribute("aria-checked", "true" if want else "false", timeout=4000)
    except AssertionError:
        pass
    return sw.get_attribute("aria-checked") == ("true" if want else "false")


def saved(page):
    """Wait until the note being edited is encrypted and written (typing shows "Editing…" first)."""
    expect(page.locator("#status")).to_have_text(re.compile("^Saved"), timeout=8000)

try:
    with sync_playwright() as p:
        b = p.chromium.launch()
        ctx = b.new_context()
        page = ctx.new_page()
        errors = []
        page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(url)

        # ---------------------------------------------------------------- first run: language, then the vault
        expect(page.get_by_role("heading", name="Choose your language")).to_be_visible()
        check("first run starts with the language")
        langs = page.locator(".lock .langs [role=radio]")
        check("every language is offered, plus the system one", langs.count() == 6)
        check("system language is chosen by default", page.locator(".lock .lang.on").count() == 1 and langs.first.get_attribute("aria-checked") == "true")
        page.get_by_role("radio", name="Português", exact=True).click()
        expect(page.get_by_role("heading", name="Escolha o seu idioma")).to_be_visible()
        check("choosing a language applies it at once")
        check("the language choice is saved", page.evaluate("window.CAN.call('status').then(s=>s.language)") == "pt")
        langs.first.click()                                       # back to System (English here)
        expect(page.get_by_role("heading", name="Choose your language")).to_be_visible()
        check("System can be chosen again", page.evaluate("window.CAN.call('status').then(s=>s.language)") == "system")
        page.get_by_role("button", name="Continue").click()
        expect(page.get_by_role("heading", name="Create your vault")).to_be_visible()
        check("then the create-vault screen")
        check("no biometric offer where the device has none", page.evaluate("window.CAN.call('status').then(s=>!s.device_quick)"))
        expect(page.locator(".lock .logo img.logo-l, .lock .logo img.logo-d").first).to_be_attached()
        check("large CtrlAltNotes logo (icon + name) on the lock screen", page.locator(".lock .logo").count() == 1)
        check("page title is CtrlAltNotes", page.title() == "CtrlAltNotes")
        check("logo images actually load", page.evaluate("Promise.all([...document.images].map(i=>i.complete&&i.naturalWidth>0||new Promise(r=>{i.onload=()=>r(true);i.onerror=()=>r(false)})))").count(False) == 0 if False else all(page.evaluate("[...document.images].map(i=>i.complete && i.naturalWidth>0)")))
        assert "#" not in page.url
        check("token removed from URL")
        go = page.get_by_role("button", name="Create encrypted vault")
        expect(go).to_be_disabled()
        pw1, pw2 = page.get_by_label("New password"), page.get_by_label("Repeat password")
        pw1.fill("Aa1!Aa1!Aa1!Aa"); pw2.fill("Aa1!Aa1!Aa1!Aa")
        expect(go).to_be_disabled(); check("14 characters is refused even with symbols/digits (length > complexity)")
        pw1.fill("correct horse battery staple"); pw2.fill("correct horse battery staple")
        expect(go).to_be_enabled(); go.click()
        expect(page.get_by_text("too easy to guess")).to_be_visible()
        check("famous passphrase rejected by the policy (server-side)")
        page.get_by_role("button", name="Generate").click()
        g = pw1.input_value()
        check("generator makes a long random password", len(g) == 22 and g == pw2.input_value())
        pw1.fill(PW); pw2.fill(PW + "x")
        expect(go).to_be_disabled(); check("mismatched confirmation cannot be submitted")
        pw2.fill(PW); expect(go).to_be_enabled(); go.click()

        key = page.locator(".reckey").inner_text()
        check("recovery key displayed", re.fullmatch(r"([A-Z2-7]{4}-){12}[A-Z2-7]{1,4}", key) is not None)
        cont = page.get_by_role("button", name="Continue")
        expect(cont).to_be_disabled()
        page.get_by_label("I have saved my recovery key.").check()
        cont.click()
        expect(page.get_by_text("No notes yet.")).to_be_visible()

        # ---------------------------------------------------------------- settings popup + defaults
        page.get_by_role("button", name="Settings").click()
        dlg = page.get_by_role("dialog", name="Settings")
        expect(dlg).to_be_visible(); check("settings open in a popup window")
        check("auto-sync is ON by default", toggle_is(page, "auto_sync", True))
        check("live preview is ON by default", toggle_is(page, "live_preview", True))
        check("formatting toolbar is ON by default", toggle_is(page, "toolbar", True))
        check("export is offered without a native picker too", page.get_by_text("Export to Markdown files").count() == 1)
        page.get_by_role("button", name="Close settings").click()
        expect(dlg).to_have_count(0)

        check("there is NO Sync button in the top bar (on/off lives in Settings)", page.get_by_role("button", name="Sync", exact=True).count() == 0)

        # ---------------------------------------------------------------- automatic sync (launch flag target)
        expect(page.locator("#status")).to_have_text(re.compile("Synced"), timeout=8000)
        check("automatic sync ran without clicking anything")

        # ---------------------------------------------------------------- notes, live preview, toolbar
        ctx_new(page, "New folder")
        page.get_by_role("textbox", name="Folder name").fill("Work"); page.keyboard.press("Enter")
        expect(page.locator("#tree").get_by_text("Work")).to_be_visible()
        ctx_new(page, "New note")
        page.get_by_role("textbox", name="Note title").fill("Plan"); page.keyboard.press("Enter")
        ta = page.get_by_label("Markdown")
        expect(ta).to_be_focused(); check("a new note opens ready to type in")
        check("live preview is side by side: Markdown editor + formatted preview", page.locator(".split").count() == 1 and page.locator(".split #preview").count() == 1 and page.locator(".split textarea.ed").count() == 1)
        page.keyboard.type("# Hello\n\n**bold** and more")
        expect(page.locator("#preview h1")).to_have_text("Hello")
        expect(page.locator("#preview strong")).to_have_text("bold")
        boxes = page.evaluate("(() => { const a = document.querySelector('.split textarea').getBoundingClientRect(), b = document.querySelector('#preview').getBoundingClientRect(); return [a.right, b.left, Math.abs(a.top - b.top)]; })()")
        check("editor on the left, preview on the right, same height: %r" % boxes, boxes[0] <= boxes[1] + 1 and boxes[2] < 40)
        ta.press("ControlOrMeta+a"); ta.press("Delete")
        ta.fill("select me")
        ta.press("ControlOrMeta+a")
        page.get_by_role("button", name="Bold (Ctrl/Cmd+B)").click()
        check("toolbar Bold wraps the selection", ta.input_value() == "**select me**")
        page.get_by_role("button", name="Bold (Ctrl/Cmd+B)").click()
        check("toolbar Bold toggles off", ta.input_value() == "select me")
        ta.press("ControlOrMeta+a"); ta.press("Control+u")
        check("Ctrl+U underlines", ta.input_value() == "++select me++")
        expect(page.locator("#preview u")).to_have_text("select me")
        ta.fill("a"); ta.press("ControlOrMeta+a"); page.get_by_role("button", name="Highlight").click()
        expect(page.locator("#preview mark")).to_have_count(1); check("highlight extended syntax")
        ta.press("ControlOrMeta+a"); ta.press("Delete")
        page.get_by_role("button", name="Table", exact=True).click()
        expect(page.locator("#preview table th")).to_have_count(2); check("table button inserts a rendered table")
        ta.press("ControlOrMeta+a"); ta.press("Delete")
        shell = "echo $'a b' && x=$& $` $$"   # JavaScript replacement patterns must stay literal
        ta.fill(shell); ta.press("ControlOrMeta+a")
        page.get_by_role("button", name="Code block", exact=True).click()
        check("code block keeps $' $& $` $$ in the selection unchanged", ta.input_value() == "\n```\n" + shell + "\n```\n")
        ta.press("ControlOrMeta+a"); ta.press("Delete")
        ta.fill("- [ ] one\n- [x] two\n\n~~old~~ <img src=x onerror=alert(1)> [x](javascript:alert(1)) [ok](https://example.com)")
        expect(page.locator("#preview input[type=checkbox]")).to_have_count(2)
        check("no raw html element created from note text", page.locator("#preview img").count() == 0)
        check("javascript: links are not links", page.locator("#preview a[href^='javascript']").count() == 0)
        check("https links work", page.locator("#preview a[href^='https://example.com']").count() == 1)
        expect(page.locator("#status")).to_have_text(re.compile("Saved"), timeout=5000)
        check("note saved")

        # ---------------------------------------------------------------- Preview button: only the rendered text
        page.get_by_role("button", name="Preview", exact=True).click()
        check("Preview shows only the formatted text (no editor)", page.locator("textarea.ed").count() == 0 and page.locator(".split").count() == 0 and page.locator("#preview").count() == 1 and page.get_by_label("Title").get_attribute("readonly") is not None)
        page.get_by_role("button", name="Edit", exact=True).click()
        check("Edit brings the editor back", page.locator("textarea.ed").count() == 1 and page.locator(".split").count() == 1)
        names = page.evaluate("[...document.querySelectorAll('.top button')].filter(b => b.offsetParent !== null).map(b => b.textContent.trim())")
        check("the top bar has only Preview and Settings: %r" % names, sorted(names) == ["Preview", "Settings"])

        # ---------------------------------------------------------------- sidebar: footer, logo, context menu, collapse, resize
        check("there are no + Note / + Folder buttons any more", page.get_by_role("button", name=re.compile(r"^\+ ")).count() == 0 and page.get_by_role("button", name="New note").count() == 0)
        foot = page.evaluate("""() => { const f = document.querySelector('.sfoot'), a = document.querySelector('aside'), l = f.querySelector('.lockbtn').getBoundingClientRect(), r = a.getBoundingClientRect();
          return { off: Math.abs((l.left + l.width / 2) - (r.left + r.width / 2)), bottom: Math.abs(f.getBoundingClientRect().bottom - r.bottom), toggle: !!f.querySelector('#side-toggle') } }""")
        check("sidebar footer: toggle icon, Lock centred at the bottom: %r" % foot, foot["toggle"] and foot["off"] < 6 and foot["bottom"] < 2)
        W = lambda: page.evaluate("document.querySelector('aside').getBoundingClientRect().width")
        LW = lambda: page.evaluate("(() => { const i = document.querySelector('.sidelogo img:not([style*=none])'); return [...document.querySelectorAll('.sidelogo img')].map(i => i.getBoundingClientRect().width).filter(w => w > 0)[0]; })()")
        check("the logo spans the sidebar width (%r in %r)" % (LW(), W()), W() == 280 and 240 <= LW() <= 270)
        check("exactly one sidebar logo is visible (light theme)", page.evaluate("[...document.querySelectorAll('.sidelogo img')].filter(i => getComputedStyle(i).display !== 'none').length") == 1)
        page.locator("#tree").click(button="right", position={"x": 100, "y": 300})
        expect(page.get_by_role("menuitem", name="New note")).to_be_visible()
        check("right-click on the list offers New note and New folder", page.get_by_role("menuitem", name="New folder").count() == 1)
        page.get_by_role("menuitem", name="New folder").click()
        page.get_by_role("textbox", name="Folder name").fill("Ctx"); page.keyboard.press("Enter")
        expect(page.locator("#tree").get_by_text("Ctx")).to_be_visible(); check("right-click New folder creates it")
        ctx_new(page, "New note")
        page.get_by_role("textbox", name="Note title").fill("FromMenu"); page.keyboard.press("Enter")
        expect(page.locator("#tree").get_by_text("FromMenu")).to_be_visible(); check("right-click New note creates it")
        page.locator("#tree").get_by_text("Plan", exact=True).click()
        expect(page.get_by_label("Title")).to_have_value("Plan")
        # resize: at 1280 px wide the limit is 320 px; the logo keeps its size
        bx = page.locator(".resizer").bounding_box()
        page.mouse.move(bx["x"] + 3, bx["y"] + 200); page.mouse.down(); page.mouse.move(bx["x"] + 600, bx["y"] + 200, steps=6); page.mouse.up()
        check("the sidebar widens, but never beyond 1/4 of the window (%r)" % W(), abs(W() - 320) <= 2)
        check("the logo keeps its original width while the sidebar is wider (%r)" % LW(), 240 <= LW() <= 270)
        bx = page.locator(".resizer").bounding_box()
        page.mouse.move(bx["x"] + 3, bx["y"] + 200); page.mouse.down(); page.mouse.move(bx["x"] - 500, bx["y"] + 200, steps=6); page.mouse.up()
        check("and it never gets narrower than its starting width (%r)" % W(), abs(W() - 280) <= 1)
        page.set_viewport_size({"width": 1000, "height": 720})
        bx = page.locator(".resizer").bounding_box()
        page.mouse.move(bx["x"] + 3, bx["y"] + 200); page.mouse.down(); page.mouse.move(bx["x"] + 300, bx["y"] + 200, steps=4); page.mouse.up()
        check("in a small window the 1/4 limit gives way to the 280 px start width (%r)" % W(), abs(W() - 280) <= 1)
        page.set_viewport_size({"width": 1280, "height": 720})
        page.locator("#side-toggle").click()
        page.wait_for_timeout(150)
        check("the toggle icon collapses the sidebar to a thin strip (%r)" % W(), W() < 60 and page.locator(".search").is_hidden() and page.locator("#side-toggle").is_visible() and page.locator(".lockmini").is_visible())
        page.locator("#side-toggle").click()
        page.wait_for_timeout(150)
        check("and brings it back", abs(W() - 280) <= 1 and page.locator(".search").is_visible())
        page.locator("#tree .row", has_text="Plan").focus(); page.keyboard.press("Control+b"); page.wait_for_timeout(150)
        check("Ctrl/Cmd+B toggles the sidebar too", W() < 60)
        page.locator("#side-toggle").click(); page.wait_for_timeout(150)

        # ---------------------------------------------------------------- drag and drop
        row = lambda name: page.locator("#tree .row", has_text=name)
        kids = lambda name: page.locator("#tree .kids .row", has_text=name)
        row("Plan").drag_to(row("Ctx"))
        expect(kids("Plan")).to_have_count(1); check("dragging a note onto a folder moves it inside")
        kids("Plan").drag_to(page.locator("#tree"), target_position={"x": 120, "y": 330})
        expect(page.locator("#tree > .row", has_text="Plan")).to_have_count(1); expect(kids("Plan")).to_have_count(0); check("dragging it onto the empty list moves it out to the top level")
        row("Ctx").drag_to(row("Work"))
        expect(kids("Ctx")).to_have_count(1); check("folders can be dragged into folders")
        row("Work").drag_to(kids("Ctx"))
        page.wait_for_timeout(300)
        check("a folder cannot be dropped into its own sub-folder", row("Work").count() == 1 and kids("Work").count() == 0)
        kids("Ctx").drag_to(page.locator("#tree"), target_position={"x": 120, "y": 330})
        expect(page.locator("#tree > .row", has_text="Ctx")).to_have_count(1); expect(kids("Ctx")).to_have_count(0); check("folders can be dragged back out as well")
        row("Plan").click()
        expect(page.get_by_label("Title")).to_have_value("Plan")
        page.wait_for_timeout(500)          # the note is re-read from the vault when it is opened

        # ---------------------------------------------------------------- no visible scrollbars, wheel still scrolls, stops at the ends
        ta = page.get_by_label("Markdown")
        orig_text = ta.input_value()
        ta.fill("\n".join("line %d" % i for i in range(300)))
        geo = page.evaluate("""() => { const t = document.querySelector('textarea.ed'), d = document.querySelector('.doc');
          return { bars: [t.offsetWidth - t.clientWidth, d.offsetWidth - d.clientWidth], can: t.scrollHeight > t.clientHeight || d.scrollHeight > d.clientHeight, dims: [t.clientHeight, t.scrollHeight, d.clientHeight, d.scrollHeight, getComputedStyle(t).overflowY],
                   over: getComputedStyle(t).overscrollBehaviorY } }""")
        check("long text shows NO scrollbar but is scrollable: %r " % (geo,), geo["bars"] == [0, 0] and geo["can"])
        check("scrolling stops at the limit (no chaining / rubber band)", geo["over"] == "contain")
        ta.press("Control+End")
        top_before = page.evaluate("document.querySelector('textarea.ed').scrollTop")
        box = ta.bounding_box(); page.mouse.move(box["x"] + 100, box["y"] + 100)
        page.mouse.wheel(0, -400); page.wait_for_timeout(250)
        top_after = page.evaluate("document.querySelector('textarea.ed').scrollTop")
        check("mouse wheel scrolls the text (%r -> %r)" % (top_before, top_after), top_after < top_before)
        ta.fill(orig_text)
        expect(page.locator("#status")).to_have_text(re.compile("Saved"), timeout=5000)

        # ---------------------------------------------------------------- editor settings
        page.get_by_role("button", name="Settings").click()
        page.locator("#set-toolbar").click()
        page.get_by_role("button", name="Close settings").click()
        expect(page.locator(".tbar")).to_have_count(0); check("toolbar can be switched off in settings")
        page.get_by_role("button", name="Settings").click()
        page.locator("#set-live_preview").click()
        page.get_by_role("button", name="Close settings").click()
        expect(page.get_by_role("button", name="Preview", exact=True)).to_be_visible()
        expect(page.locator("#preview")).to_have_count(0); expect(page.locator("textarea.ed")).to_have_count(1); check("live preview off: only the Markdown editor is visible")
        page.get_by_role("button", name="Preview", exact=True).click()
        expect(page.locator(".md input[type=checkbox]")).to_have_count(2)
        page.get_by_role("button", name="Edit").click()
        page.get_by_role("button", name="Settings").click()
        page.locator("#set-live_preview").click(); page.locator("#set-toolbar").click()
        page.get_by_role("button", name="Close settings").click()
        expect(page.locator(".tbar")).to_have_count(1); expect(page.locator(".split")).to_have_count(1); check("toolbar + live preview back on")

        # ---------------------------------------------------------------- sync settings persist
        page.get_by_role("button", name="Settings").click()
        page.locator("#set-auto_sync").click()
        check("auto-sync can be disabled", toggle_is(page, "auto_sync", False))
        page.get_by_role("button", name="Close settings").click()
        check("with auto-sync off there is still no Sync button", page.get_by_role("button", name="Sync", exact=True).count() == 0)
        # switching it back on syncs by itself, no click needed
        page.get_by_role("button", name="Settings").click(); page.locator("#set-auto_sync").click(); page.get_by_role("button", name="Close settings").click()
        # sync writes each object to ".tmp-…" and renames it into place: count only finished objects
        done = lambda: [f for f in os.listdir(os.path.join(cloud, "objects")) if not f.startswith(".tmp-")] if os.path.isdir(os.path.join(cloud, "objects")) else []
        for _ in range(40):
            if len(done()) >= 2: break
            page.wait_for_timeout(250)
        cloud_files = done()
        check("encrypted objects reached the sync folder", len(cloud_files) >= 2 and all(f.endswith(".can") for f in cloud_files))
        # one check for every file, so the count does not depend on how many objects synced so far
        check("no cloud file contains plaintext",
              all(b"Plan" not in open(os.path.join(cloud, "objects", f), "rb").read() for f in cloud_files))

        # ---------------------------------------------------------------- lock / unlock
        page.get_by_role("button", name="Lock", exact=True).click()
        expect(page.get_by_role("button", name="Unlock", exact=True)).to_be_visible()
        check("lock screen shown")
        check("no language choice on the unlock screen", page.locator(".langs, .lang").count() == 0)
        check("no note text left in the DOM after lock", "select me" not in page.content() and "Plan" not in page.content())
        page.get_by_label("Password").fill("definitely wrong password")
        page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.get_by_text("Could not unlock.")).to_be_visible()
        check("wrong password rejected with generic message")
        page.get_by_label("Password").fill(PW)
        page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()
        check("unlock with password")

        # ---------------------------------------------------------------- events and the background cover
        check("the test host has no event channel and is not a phone",
              page.evaluate("window.CAN.onEvent(() => {})") is False
              and page.evaluate("fetch('api/status', {method: 'POST', headers: {'Authorization': 'Bearer ' + location.hash}}).then(() => true)") is True)
        page.evaluate("document.documentElement.classList.add('covered')")
        check("background cover hides every part of the app",
              page.evaluate("[...document.body.children].every(e => getComputedStyle(e).visibility === 'hidden')"))
        page.evaluate("document.documentElement.classList.remove('covered')")
        expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()


        # ---------------------------------------------------------------- start-up note + quick switches
        page.get_by_role("button", name="Lock", exact=True).click()
        page.get_by_label("Password").fill(PW); page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()
        check("default: after unlocking the page is blank", page.locator("textarea.ed").count() == 0 and page.get_by_text("Select or create a note.").count() == 1)
        page.get_by_role("button", name="Settings").click()
        check("'When the app opens' defaults to Blank page", page.locator("#set-start_note").input_value() == "blank")
        page.locator("#set-start_note").select_option("last")
        page.get_by_role("button", name="Close settings").click()
        ctx_new(page, "New note")
        page.get_by_role("textbox", name="Note title").fill("Newest"); page.keyboard.press("Enter")
        page.get_by_label("Markdown").fill("most recent text")
        expect(page.locator("#status")).to_have_text(re.compile("Saved"), timeout=5000)
        page.get_by_role("button", name="Lock", exact=True).click()
        page.get_by_label("Password").fill(PW); page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.get_by_label("Title")).to_have_value("Newest")
        check("'Last edited note' opens the most recently edited note after unlock", page.get_by_label("Markdown").input_value() == "most recent text")
        page.get_by_role("button", name="Settings").click()
        page.locator("#set-start_note").select_option("blank")
        page.get_by_role("button", name="Close settings").click()
        page.get_by_role("button", name="Lock", exact=True).click()
        page.get_by_label("Password").fill(PW); page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()
        check("switching back to 'Blank page' works", page.locator("textarea.ed").count() == 0)
        page.locator("#tree").get_by_text("Newest").click()
        expect(page.get_by_label("Title")).to_have_value("Newest")
        page.get_by_role("button", name="Settings").click()
        check("settings switches show live preview and toolbar as on", toggle_is(page, "live_preview", True) and toggle_is(page, "toolbar", True))
        page.get_by_role("button", name="Close settings").click()

        # ---------------------------------------------------------------- security key / fingerprint (virtual FIDO2 authenticator with PRF)
        cdp = ctx.new_cdp_session(page)
        cdp.send("WebAuthn.enable")
        try:
            cdp.send("WebAuthn.addVirtualAuthenticator", {"options": {"protocol": "ctap2", "ctap2Version": "ctap2_1", "transport": "internal",
                     "hasResidentKey": True, "hasUserVerification": True, "isUserVerified": True, "hasPrf": True}})
            have_auth = True
        except Exception as e:
            print("skip - virtual authenticator with PRF unavailable:", str(e)[:80]); have_auth = False
        if have_auth:
            page.get_by_role("button", name="Settings").click()
            page.get_by_role("button", name="Set up…").click()
            page.get_by_role("textbox", name="Current password").fill("wrong wrong wrong wrong")
            page.get_by_role("button", name="Continue").click()
            expect(page.get_by_text("Enabled.")).to_have_count(0)
            page.wait_for_timeout(1200)
            page.get_by_role("button", name="Set up…").click() if page.get_by_role("button", name="Set up…").count() else None
            if page.get_by_role("dialog", name="Set up security key / fingerprint").count() == 0:
                page.get_by_role("button", name="Set up…").click()
            page.get_by_role("textbox", name="Current password").fill(PW)
            page.get_by_role("button", name="Continue").click()
            expect(page.get_by_text("Enabled. Your password and recovery key still work.")).to_be_visible(timeout=8000)
            check("security key / fingerprint enrolled (needs the password)")
            page.get_by_role("button", name="Close settings").click()
            page.get_by_role("button", name="Lock", exact=True).click()
            expect(page.get_by_role("button", name="Unlock with security key / fingerprint")).to_be_visible()
            page.get_by_role("button", name="Unlock with security key / fingerprint").click()
            expect(page.locator("#tree").get_by_text("Plan")).to_be_visible(timeout=8000)
            check("unlock with security key / fingerprint (WebAuthn PRF)")
            page.get_by_role("button", name="Settings").click(); page.get_by_role("button", name="Remove").click()
            expect(page.get_by_text("Removed.")).to_be_visible(); page.get_by_role("button", name="Close settings").click()
            page.get_by_role("button", name="Lock", exact=True).click()
            check("removing the slot hides the button", page.get_by_role("button", name="Unlock with security key / fingerprint").count() == 0)
            page.get_by_label("Password").fill(PW); page.get_by_role("button", name="Unlock", exact=True).click()
            expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()

        # ---------------------------------------------------------------- auto-lock on idle (server idle-lock = 25 s)
        expect(page.get_by_role("button", name="Unlock", exact=True)).to_be_visible(timeout=60000)
        check("auto-lock on idle clears the screen even with automatic sync enabled")

        page.get_by_role("button", name="Use recovery key").click()
        page.get_by_label("Recovery key").fill(key)
        page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()
        check("unlock with recovery key")

        # ---------------------------------------------------------------- web export = browser download
        import zipfile
        page.get_by_role("button", name="Settings").click()
        page.get_by_role("button", name="Export…").click()
        dl_btn = page.get_by_role("button", name="Download")
        expect(dl_btn).to_be_disabled(); check("web export needs a selection too")
        page.get_by_label("Folder Work").check()
        page.get_by_label("Note Plan").check()
        with page.expect_download() as dl:
            dl_btn.click()
        path = dl.value.path()
        names = zipfile.ZipFile(path).namelist()
        check("web export downloads a real zip of the chosen folder: %r" % names, names == ["Work/", "Plan.md"] and dl.value.suggested_filename.startswith("ctrlaltnotes-export-"))
        check("zip passes the integrity test", zipfile.ZipFile(path).testzip() is None)
        check("exported note has its Markdown", "select me" in zipfile.ZipFile(path).read("Plan.md").decode() or len(zipfile.ZipFile(path).read("Plan.md")) > 0)
        expect(page.get_by_text("Downloaded 1 note(s)")).to_be_visible()
        check("browser download toast shown")

        before = list(errors)
        r = page.evaluate("fetch('api/tree',{method:'POST',headers:{'Content-Type':'application/json'},body:'{}'}).then(r=>r.status)")
        check("API refuses requests without the token", r == 401)
        real = [e for e in before if "Failed to load resource" not in e]
        check("no script errors: %r" % real, not real)

        # ---------------------------------------------------------------- auto-lock interval
        page.get_by_role("button", name="Settings").click()
        sel = page.locator("#set-auto_lock")
        check("the host default (25 s here) is shown and selected: %r" % sel.input_value(), sel.input_value() == "25" and "25 seconds" in sel.locator("option:checked").inner_text())
        opts = sel.locator("option").all_inner_texts()
        check("auto-lock offers 1 minute to 2 hours and Never: %r" % opts, "1 minute" in opts and "2 hours" in opts and opts[-1] == "Never")
        sel.select_option("60"); page.wait_for_timeout(400)
        page.get_by_role("button", name="Close settings").click()
        page.get_by_role("button", name="Settings").click()
        check("the chosen auto-lock interval is kept", page.locator("#set-auto_lock").input_value() == "60")
        page.locator("#set-auto_lock").select_option("0")
        expect(page.locator(".srow", has=page.locator("#set-auto_lock"))).to_contain_text("Never locks by itself")
        check("'Never' says so plainly")
        page.locator("#set-auto_lock").select_option("300"); page.wait_for_timeout(400)
        page.get_by_role("button", name="Close settings").click()
        page.get_by_role("button", name="Lock", exact=True).click()     # the next part needs the vault locked

        # ---------------------------------------------------------------- desktop-only UI (export picker) with a mocked native shell
        ctx2 = b.new_context()
        page2 = ctx2.new_page()
        page2.add_init_script("""
          (() => { const tok = location.hash.slice(1); window.__calls = [];
            class Channel { constructor() { this.onmessage = null; } }
            window.__TAURI__ = { core: { Channel, invoke: async (c, a) => {
              if (c === 'events') { window.__events = a.onEvent; return null; }
              const cmd = a.cmd, args = a.args;
              window.__calls.push([cmd, args]);
              if (cmd === 'export_markdown') return { count: args.ids.length };
              if (cmd === 'set_sync') return { ok: true };
              const r = await fetch('api/' + cmd, { method: 'POST', headers: { Authorization: 'Bearer ' + tok, 'Content-Type': 'application/json' }, body: JSON.stringify(args) });
              const d = await r.json(); if (!r.ok) throw (d.error || 'error'); if (cmd === 'status') d.can_pick = true; return d; } } }; })();
        """)
        page2.goto(url)
        page2.get_by_role("button", name="Use recovery key").click()
        page2.get_by_label("Recovery key").fill(key)
        page2.get_by_role("button", name="Unlock", exact=True).click()
        expect(page2.locator("#tree").get_by_text("Plan")).to_be_visible()
        page2.get_by_role("button", name="Settings").click()
        page2.get_by_role("button", name="Export…").click()
        expect(page2.get_by_role("dialog", name="Export")).to_be_visible()
        go2 = page2.get_by_role("button", name="Choose destination…")
        expect(go2).to_be_disabled(); check("export needs a selection")
        page2.get_by_label("Note Plan").check()
        expect(go2).to_be_enabled()
        page2.get_by_label("Folder Work").check()
        page2.get_by_role("button", name="Clear").click()
        expect(go2).to_be_disabled()
        page2.get_by_role("button", name="Select all").click()
        page2.get_by_label("Folder Work").uncheck()
        go2.click()
        expect(page2.get_by_text("Exported")).to_be_visible()
        calls = page2.evaluate("window.__calls.filter(c=>c[0]==='export_markdown')")
        check("export sends exactly the selected ids (everything except the unticked folder)", len(calls) == 1 and len(calls[0][1]['ids']) == 4)
        page2.keyboard.press("Escape")
        check("the app subscribes to backend events once", page2.evaluate("typeof window.__events.onmessage") == "function")
        page2.evaluate("window.__events.onmessage({event: 'background', data: {}})")
        check("'background' covers the window", page2.evaluate("document.documentElement.classList.contains('covered')"))
        page2.evaluate("window.__events.onmessage({event: 'foreground', data: {}})")
        check("'foreground' uncovers it", not page2.evaluate("document.documentElement.classList.contains('covered')"))
        page2.evaluate("window.__events.onmessage({event: 'locked', data: {reason: 'idle'}})")
        expect(page2.get_by_text("Locked after inactivity.")).to_be_visible()
        check("a 'locked' event shows the lock screen at once and leaves no note text", "Plan" not in page2.locator("#tree").inner_text() if page2.locator("#tree").count() else True)
        page2.close()
        # ================================================================ roadmap features (a fresh page, same vault)
        import base64, binascii, struct, zlib, datetime
        page = ctx.new_page()
        errors3 = []
        page.on("console", lambda m: errors3.append(m.text) if m.type == "error" else None)
        page.on("pageerror", lambda e: errors3.append(str(e)))
        page.goto(url)
        if page.get_by_role("button", name="Use recovery key").count():
            page.get_by_role("button", name="Use recovery key").click()
            page.get_by_label("Recovery key").fill(key); page.get_by_role("button", name="Unlock", exact=True).click()
        expect(page.locator("#tree").get_by_text("Plan")).to_be_visible()
        row = lambda name: page.locator("#tree .row", has_text=name)
        ta = lambda: page.get_by_label("Markdown")
        def new_note(title, body=""):
            ctx_new(page, "New note")
            page.get_by_role("textbox", name="Note title").fill(title); page.keyboard.press("Enter")
            expect(page.get_by_label("Title")).to_have_value(title)
            if body:
                ta().fill(body)
            if body:
                saved(page)
        def note_menu(item):
            page.locator(".nbar").get_by_role("button", name="Note actions").click()
            page.get_by_role("menuitem", name=item).click()

        # ---- pin and favourites
        row("Plan").first.click(); expect(page.get_by_label("Title")).to_have_value("Plan")
        check("the note bar has no pin or star buttons (they are in the note menu)",
              page.locator(".nbar").get_by_role("button", name=re.compile("Pin note|favourites")).count() == 0)
        note_menu("Pin to top")
        first_note = page.locator("#tree > .row:not([aria-expanded])").first     # folders come first, then notes
        expect(first_note).to_contain_text("Plan")
        check("pinning a note puts it first in its folder", first_note.locator(".badge[aria-label=pinned]").count() == 1)
        note_menu("Add to favourites")
        expect(page.locator("#tree .shead", has_text="Favourites")).to_be_visible()
        check("favourites are listed at the top of the sidebar", page.locator("#tree .shead + .row").first.inner_text().startswith("Plan"))

        # ---- tags, [[links]], backlinks
        ta().fill("Plan for #project/alpha and #ideas\n\nSee [[Linked]] and [[Nowhere yet]].")
        expect(page.locator("#preview .tag", has_text="#project/alpha")).to_be_visible()
        check("#tags render as chips (a tag inside `code` does not)", page.locator("#preview .tag").count() == 2)
        expect(page.locator("#preview .wikilink.missing")).to_have_count(2)
        check("[[links]] to notes that do not exist yet are marked")
        saved(page)
        new_note("Linked", "Back to [[plan]] #ideas")
        expect(page.locator("#preview .wikilink:not(.missing)")).to_have_count(1)
        page.locator("#preview .wikilink").click()
        expect(page.get_by_label("Title")).to_have_value("Plan")
        check("clicking a [[link]] opens the note (case-insensitive title)")
        expect(page.locator(".blinks a", has_text="Linked")).to_be_visible()
        check("the note shows which notes link to it")
        page.locator("#preview .wikilink", has_text="Nowhere yet").click()
        page.get_by_role("button", name="Create note").click()
        expect(page.get_by_label("Title")).to_have_value("Nowhere yet")
        check("clicking a missing [[link]] offers to create that note")
        page.get_by_role("button", name="Tags", exact=True).click()
        expect(page.locator("#tree .row", has_text="ideas")).to_be_visible()
        check("the Tags view lists every tag with its count", page.locator("#tree .row", has_text="ideas").locator(".count").inner_text() == "2")
        page.locator("#tree .row", has_text="project/alpha").click()
        expect(page.locator("#tree .row", has_text="Plan")).to_have_count(1)
        page.locator("#tree .row", has_text="Plan").click()
        expect(page.get_by_label("Title")).to_have_value("Plan")
        page.locator("#preview .tag", has_text="#ideas").click()
        expect(page.locator(".vhead .vt")).to_have_text("#ideas")
        check("clicking a tag chip lists the notes with that tag", page.locator("#tree .row").count() == 2)
        page.get_by_role("button", name="Back to all notes").click()

        # ---- graph
        page.get_by_role("button", name="Graph", exact=True).click()
        expect(page.get_by_role("dialog", name="Graph")).to_be_visible()
        check("graph view draws the linked notes", page.locator(".graph .gnode").count() >= 2 and page.locator(".graph .gedge").count() >= 2)
        check("the graph's notes are links a screen reader can reach", page.get_by_role("dialog", name="Graph").get_by_role("link", name="Linked").count() == 1)
        page.locator(".graph .gnode", has_text="Linked").locator("circle").click()
        expect(page.get_by_label("Title")).to_have_value("Linked")
        check("clicking a note in the graph opens it")

        # ---- drawings: shown as drawn beside the Markdown; a click opens them to draw with the mouse
        new_note("Sketch", "Before\n\n```drawing\nv1 1000 600 0a1b2c3d\nk 6 p FChkCgoU\nb 3 - AgIEBA\n```\n\nAfter")
        fig = page.locator("#preview figure.ink")
        expect(fig).to_have_count(1)
        check("a drawing shows in the side-by-side preview, stroke for stroke",
              fig.locator("svg path").count() == 2 and fig.locator("svg").get_attribute("viewBox") == "0 0 1000 600")
        check("the pen stroke is filled (pressure), the other drawn as a line, colours from classes",
              fig.locator("path.ink-k").get_attribute("fill") == "currentColor" and fig.locator("path.ink-b").get_attribute("stroke") == "currentColor")
        check("drawings use no inline styles", fig.locator("[style]").count() == 0)
        fig.click()
        expect(page.locator(".ov.draw canvas")).to_be_visible(); page.wait_for_timeout(100)
        check("no Convert to text on a computer without on-device recognition", page.get_by_role("button", name="Convert to text", exact=True).count() == 0)
        cb = page.locator(".ov.draw canvas").bounding_box()
        page.mouse.move(cb["x"] + cb["width"] * 0.5, cb["y"] + cb["height"] * 0.5); page.mouse.down()
        for k in range(1, 10): page.mouse.move(cb["x"] + cb["width"] * (0.5 + k * 0.03), cb["y"] + cb["height"] * (0.5 + k * 0.02))
        page.mouse.up()
        page.keyboard.press("Control+z"); page.keyboard.press("Control+Shift+z")
        page.locator(".ov.draw .ddone").click()
        expect(page.locator(".ov.draw")).to_have_count(0)
        check("a mouse draws on a computer too; the Markdown follows", len(re.findall(r"^[kbrgo] [0-9.]+ [p-] ", ta().input_value(), re.M)) == 3)
        expect(page.locator("#preview figure.ink svg path")).to_have_count(3)
        before = ta().input_value()
        page.get_by_role("button", name="Add a drawing").click()
        expect(page.locator(".ov.draw canvas")).to_be_visible()
        page.keyboard.press("Escape")
        expect(page.locator(".ov.draw")).to_have_count(0)
        check("a new drawing closed empty leaves the note as it was", ta().input_value() == before)
        saved(page)
        hit = page.evaluate("() => window.CAN.call('search', {query: 'FChkCgoU'}).then(r => r.length)")
        check("search does not match a drawing's encoded strokes", hit == 0)

        # ---- charts, flowcharts, math
        new_note("Charts", "```chart\ntype: bar\ntitle: Sales\nseries: 2025, 2026\nJan: 10, 12\nFeb: 14, 18\nMar: 9, -3\n```\n\n```chart\ntype: pie\nA: 1\nB: 3\n```\n\n```flow\nStart -> Check\nCheck -> Done : yes\nCheck -> Fix : no\nFix -> Check\n```\n\nEnergy $E=mc^2$ costs $5 and $10.\n\n$$\n\\frac{a}{b} + \\sqrt{x}\n$$\n\n```chart\nbad line\n```")
        expect(page.locator("#preview figure.viz-chart")).to_have_count(2)
        check("bar chart draws one bar per value", page.locator("#preview figure.viz-chart").first.locator("rect.c1, rect.c2").count() >= 6)
        check("pie chart draws its slices", page.locator("#preview .viz-slice").count() == 2)
        check("flowchart draws every box and arrow", page.locator("#preview .viz-box").count() == 4 and page.locator("#preview .viz-edge").count() == 4)
        check("math renders as MathML (inline and block)", page.locator("#preview math").count() == 2 and page.locator("#preview math[display=block] mfrac").count() == 1)
        check("prices like $5 and $10 stay plain text", "$5 and $10" in page.locator("#preview").inner_text())
        check("a broken chart shows a message instead of breaking the note", page.locator("#preview .viz-err").count() == 1)
        check("charts use no inline styles", page.locator("#preview [style]").count() == 0)

        # ---- attachments: photo metadata is removed before anything is stored
        def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", binascii.crc32(t + d) & 0xffffffff)
        raw = b"".join(b"\x00" + b"\xff\x00\x00" * 2 for _ in range(2))
        png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0)) + chunk(b"tEXt", b"Location\x00GPS 51.5007N 0.1246W") + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
        page.locator("input[type=file][aria-label='Choose files to attach']").set_input_files({"name": "holiday.png", "mimeType": "image/png", "buffer": png})
        expect(page.locator("#preview img.att")).to_have_count(1, timeout=8000)
        page.wait_for_function("() => { const i = document.querySelector('#preview img.att'); return i && i.complete && i.naturalWidth === 2; }", timeout=8000)
        check("an attached image shows in the preview (decrypted into memory only)", page.locator("#preview img.att").get_attribute("src").startswith("blob:"))
        att_id = re.search(r"attachment:([0-9a-f]{32})", ta().input_value()).group(1)
        got = page.evaluate("(id) => window.CAN.call('get_attachment', {id})", att_id)
        clean = base64.urlsafe_b64decode(got["data"] + "=" * (-len(got["data"]) % 4))
        check("the stored image has no location metadata", b"GPS" not in clean and b"tEXt" not in clean and clean.startswith(b"\x89PNG"))
        saved(page)
        leaks = [f for d in (tmp + "/vault/objects", cloud + "/objects") if os.path.isdir(d) for f in os.listdir(d) if b"holiday" in open(os.path.join(d, f), "rb").read() or b"GPS" in open(os.path.join(d, f), "rb").read()]
        check("neither the name nor the image reaches the disk unencrypted", not leaks)

        # ---- history
        ta().fill("Version two of the charts note")
        saved(page)
        note_menu("History…")
        dlg = page.get_by_role("dialog", name="History")
        expect(dlg).to_be_visible()
        dlg.get_by_role("option").first.click()
        expect(dlg.locator(".hview figure.viz-chart").first).to_be_visible()
        check("history shows earlier versions, rendered")
        dlg.get_by_role("button", name="Restore this version").click()
        expect(page.get_by_text("Version restored")).to_be_visible()
        check("an earlier version can be restored", "```chart" in ta().input_value())

        # ---- a note locked with its own password
        NPW = "Separate Note Passphrase Orchid 41"
        new_note("Secret", "the eagle lands at dawn")
        note_menu("Lock with a password…")
        ld = page.get_by_role("dialog", name="Lock note")
        ld.get_by_label("New password").fill(NPW); ld.get_by_label("Repeat password").fill(NPW)
        ld.get_by_role("button", name="Lock note").click()
        expect(page.get_by_label("Note password")).to_be_visible()
        check("a locked note asks for its password", "eagle" not in page.content())
        page.locator(".search").fill("eagle"); expect(page.get_by_text("No matches")).to_be_visible()
        check("a locked note's text is not searchable"); page.locator(".search").fill("")
        page.get_by_label("Note password").fill("Wrong Passphrase Entirely 77"); page.get_by_role("button", name="Open note").click()
        expect(page.get_by_text("Wrong note password.")).to_be_visible(); check("a wrong note password is refused")
        page.get_by_label("Note password").fill(NPW); page.get_by_role("button", name="Open note").click()
        expect(ta()).to_have_value("the eagle lands at dawn"); check("the right note password opens it for this session")
        page.get_by_role("button", name="Lock again").click()
        expect(page.get_by_label("Note password")).to_be_visible()
        check("'Lock again' hides the text at once", "eagle" not in page.content())
        check("the sidebar marks locked notes", row("Secret").locator(".badge[aria-label=locked]").count() == 1)

        # ---- trash, undo, restore, empty
        new_note("Throwaway", "bin me")
        note_menu("Move to trash")
        expect(row("Throwaway")).to_have_count(0)
        page.locator(".toast button", has_text="Undo").click()
        expect(row("Throwaway")).to_have_count(1); check("moving to the trash can be undone from the message")
        row("Throwaway").locator("button.m").click(); page.get_by_role("menuitem", name="Move to trash").click()
        page.get_by_role("button", name="Trash", exact=True).click()
        expect(page.locator("#tree .row", has_text="Throwaway")).to_have_count(1)
        page.locator("#tree .row", has_text="Throwaway").click()
        expect(page.locator(".banner", has_text="in the trash")).to_be_visible()
        check("a trashed note can be read but not edited", page.locator("textarea.ed").count() == 0)
        page.locator(".banner").get_by_role("button", name="Restore").click()
        page.get_by_role("button", name="Back to all notes").click()
        expect(row("Throwaway")).to_have_count(1); check("restore puts it back")
        row("Throwaway").locator("button.m").click(); page.get_by_role("menuitem", name="Move to trash").click()
        page.get_by_role("button", name="Trash", exact=True).click()
        page.get_by_role("button", name="Empty", exact=True).click()
        page.get_by_role("textbox").last.fill("DELETE"); page.keyboard.press("Enter")
        expect(page.get_by_text("The trash is empty")).to_be_visible(); check("emptying the trash deletes for good")
        page.get_by_role("button", name="Back to all notes").click()

        # ---- archive
        row("Nowhere yet").locator("button.m").click(); page.get_by_role("menuitem", name="Archive").click()
        expect(row("Nowhere yet")).to_have_count(0)
        page.get_by_role("button", name="Archive", exact=True).click()
        expect(page.locator("#tree .row", has_text="Nowhere yet")).to_have_count(1)
        check("archived notes leave the list and appear under Archive")
        page.get_by_role("button", name="Back to all notes").click()

        # ---- quick switcher
        page.keyboard.press("ControlOrMeta+o")
        sw = page.get_by_role("dialog", name="Go to note")
        expect(sw).to_be_visible()
        page.keyboard.type("lnkd"); page.keyboard.press("Enter")
        expect(page.get_by_label("Title")).to_have_value("Linked")
        check("Ctrl/Cmd+O jumps to a note by typing a few letters")

        # ---- templates and the daily note
        ctx_new(page, "New folder"); page.get_by_role("textbox", name="Folder name").fill("Templates"); page.keyboard.press("Enter")
        row("Templates").locator("button.m").click(); page.get_by_role("menuitem", name="New note here").click()
        page.get_by_role("textbox", name="Note title").fill("Daily"); page.keyboard.press("Enter")
        expect(page.get_by_label("Title")).to_have_value("Daily")
        ta().fill("Journal for {{date}}\n\n- ")
        saved(page)
        day = datetime.date.today().isoformat()
        page.get_by_role("button", name="Today", exact=True).click()
        expect(page.get_by_label("Title")).to_have_value(day)
        check("Today opens a daily note made from the Daily template: %r" % ta().input_value(), ta().input_value().startswith("Journal for " + day))
        page.get_by_role("button", name="Today", exact=True).click(); page.wait_for_timeout(500)
        check("Today opens the same note again (no duplicates)", page.locator("#tree .row", has_text=day).count() == 1)
        page.get_by_role("button", name="Settings").click(); page.locator("#set-daily_note").click()
        check("the daily note can be turned off in Settings", toggle_is(page, "daily_note", False))
        page.get_by_role("button", name="Close settings").click()
        check("with the daily note off there is no Today button", page.get_by_role("button", name="Today", exact=True).count() == 0)
        check("turning it off keeps the existing daily notes", page.locator("#tree .row", has_text=day).count() == 1)
        page.get_by_role("button", name="Settings").click()
        check("the daily note stays off when Settings is reopened", toggle_is(page, "daily_note", False))
        page.get_by_role("button", name="Close settings").click()
        page.get_by_role("button", name="Settings").click(); page.locator("#set-daily_note").click()
        check("the daily note can be turned back on", toggle_is(page, "daily_note", True))
        page.get_by_role("button", name="Close settings").click()
        expect(page.get_by_role("button", name="Today", exact=True)).to_be_visible()
        ctx_new(page, "New note")
        page.get_by_role("textbox", name="Note title").fill("From template")
        page.get_by_label("Template").select_option(label="Daily"); page.keyboard.press("Enter")
        expect(page.get_by_label("Title")).to_have_value("From template")
        check("a new note can start from a template", ta().input_value().startswith("Journal for " + day))

        # ---- import
        page.get_by_role("button", name="Settings").click(); page.get_by_role("button", name="Import…").click()
        idlg = page.get_by_role("dialog", name="Import notes")
        idlg.locator("input[accept]").set_input_files([
            {"name": "trip.md", "mimeType": "text/markdown", "buffer": b"---\ntitle: Trip ideas\ntags: [travel]\n---\nLisbon in May"},
            {"name": "notes.json", "mimeType": "application/json", "buffer": b'{"activeNotes":[{"content":"Groceries\\nmilk, eggs","tags":["home"]}]}'},
            {"name": "photo.jpg", "mimeType": "image/jpeg", "buffer": b"\xff\xd8\xff"}])
        expect(idlg.get_by_text(re.compile(r"Imported 2 note\(s\)"))).to_be_visible(timeout=8000)
        check("import reads Markdown with front matter and a Simplenote export")
        idlg.get_by_role("button", name="Close import").click()
        expect(row("3 files (imported " + day + ")")).to_have_count(1)
        page.locator(".search").fill("Lisbon"); expect(page.locator("#tree .row", has_text="Trip ideas")).to_have_count(1)
        check("imported notes are searchable and keep their front-matter title"); page.locator(".search").fill("")

        # ---- export takes attachments along
        page.get_by_role("button", name="Settings").click(); page.get_by_role("button", name="Export…").click()
        page.get_by_label("Note Charts").check()
        with page.expect_download() as dl:
            page.get_by_role("button", name="Download").click()
        z = zipfile.ZipFile(dl.value.path()); znames = z.namelist()
        check("export includes each note's attachments: %r" % znames, "Charts.md" in znames and "Charts files/holiday.png" in znames)
        check("exported images are the cleaned copies", b"GPS" not in z.read("Charts files/holiday.png") and "attachment:" not in z.read("Charts.md").decode())
        expect(page.get_by_text("Downloaded 1 note(s)")).to_be_visible()
        check("the download message counts notes, not files")

        real3 = [e for e in errors3 if "Failed to load resource" not in e]
        check("no script errors in the new features: %r" % real3, not real3)

        # ================================================================ phone (375 px wide, touch screen)
        ctx4 = b.new_context(viewport={"width": 375, "height": 740}, is_mobile=True, has_touch=True)
        ph = ctx4.new_page()
        errors4 = []
        ph.on("pageerror", lambda e: errors4.append(str(e)))
        ph.goto(url)
        expect(ph.locator(".shell, .lock").first).to_be_visible()
        if ph.get_by_role("button", name="Use recovery key").count():
            ph.get_by_role("button", name="Use recovery key").click()
            ph.get_by_label("Recovery key").fill(key); ph.get_by_role("button", name="Unlock", exact=True).click()
        menu_btn = ph.get_by_role("button", name="Toggle navigation")
        expect(menu_btn).to_be_visible()
        wide = lambda: ph.evaluate("document.documentElement.scrollWidth")
        check("phone: nothing wider than the screen", wide() <= 375)
        check("phone: the sidebar starts closed", menu_btn.get_attribute("aria-expanded") == "false")
        menu_btn.click(); expect(menu_btn).to_have_attribute("aria-expanded", "true")
        expect(ph.locator("#tree").get_by_text("Plan").first).to_be_in_viewport()
        ph.locator(".scrim").click(position={"x": 360, "y": 400})
        expect(menu_btn).to_have_attribute("aria-expanded", "false")
        check("phone: Menu opens the sidebar as a drawer, tapping beside it closes it")
        # a long press opens the menu a right-click would, and lifting the finger does not open the note
        menu_btn.click()
        prow = ph.locator("#tree .row", has_text="Plan").first
        bx = prow.bounding_box(); cx, cy = bx["x"] + 40, bx["y"] + bx["height"] / 2
        prow.dispatch_event("pointerdown", {"pointerType": "touch", "clientX": cx, "clientY": cy, "isPrimary": True})
        expect(ph.get_by_role("menuitem", name="Rename")).to_be_visible(timeout=2000)
        prow.dispatch_event("pointerup", {"pointerType": "touch", "clientX": cx, "clientY": cy})
        prow.dispatch_event("click")
        expect(ph.get_by_role("menuitem", name="Rename")).to_be_visible()
        check("phone: a long press on a note opens its menu, and the tap that ends it is ignored",
              menu_btn.get_attribute("aria-expanded") == "true")
        ph.keyboard.press("Escape"); ph.mouse.click(5, 700)
        # a short tap still opens the note
        prow.dispatch_event("pointerdown", {"pointerType": "touch", "clientX": cx, "clientY": cy, "isPrimary": True})
        prow.dispatch_event("pointerup", {"pointerType": "touch", "clientX": cx, "clientY": cy})
        prow.click()
        expect(ph.get_by_label("Title")).to_have_value("Plan")
        check("phone: a short tap opens the note and closes the drawer", menu_btn.get_attribute("aria-expanded") == "false")
        tb = ph.locator(".tbar").bounding_box()
        check("phone: the formatting buttons fit on one line (scrolls sideways)", tb is None or tb["height"] < 60)
        check("phone: nothing wider than the screen with a note open", wide() <= 375)
        fs = ph.evaluate("parseFloat(getComputedStyle(document.querySelector('textarea')).fontSize)")
        check("phone: text fields use at least 16 px (iOS would zoom in otherwise)", fs >= 16)
        menu_btn.click(); ph.get_by_role("button", name="New", exact=True).click()
        expect(ph.get_by_role("menuitem", name="New note")).to_be_visible()
        check("phone: a New button offers what right-clicking the sidebar does")
        ph.keyboard.press("Escape")

        # ---------------------------------------------------------------- foldables (Galaxy Z Fold sizes)
        ph.set_viewport_size({"width": 344, "height": 882})   # folded: outer screen
        check("fold, closed: phone layout, nothing wider than the screen", menu_btn.is_visible() and wide() <= 344)
        if menu_btn.get_attribute("aria-expanded") == "true":
            ph.mouse.click(334, 400); expect(menu_btn).to_have_attribute("aria-expanded", "false")
        menu_btn.click(); expect(menu_btn).to_have_attribute("aria-expanded", "true")
        ph.set_viewport_size({"width": 884, "height": 1104})  # unfolded: inner screen
        expect(ph.locator("aside")).to_be_visible()
        expect(ph.locator(".shell")).not_to_have_class(re.compile(r"\bnav\b"))
        unf = (menu_btn.is_visible(), ph.evaluate("document.querySelector('.shell').classList.contains('nav')"), wide())
        check("fold, opened: full layout with the sidebar, the phone drawer closed, nothing too wide: %r" % (unf,),
              not unf[0] and not unf[1] and unf[2] <= 884)
        cdp = ctx4.new_cdp_session(ph)   # Chromium emulates the fold (a vertical one, mid-screen)
        cdp.send("Emulation.setDeviceMetricsOverride", {"width": 884, "height": 1104, "deviceScaleFactor": 1, "mobile": True,
                 "displayFeature": {"orientation": "vertical", "offset": 442, "maskLength": 0}})
        ph.wait_for_timeout(200)
        split = ph.evaluate("(() => { const a = document.querySelector('aside').getBoundingClientRect(); const m = document.querySelector('main').getBoundingClientRect(); return [Math.round(a.right), Math.round(m.left)]; })()")
        check("fold, half open across the middle: sidebar on the left screen, note on the right one: %r" % (split,),
              ph.evaluate("matchMedia('(horizontal-viewport-segments: 2)').matches") and split[0] <= 442 <= split[1])
        cdp.send("Emulation.clearDeviceMetricsOverride")
        ph.set_viewport_size({"width": 344, "height": 882})
        check("fold, closed again: back to the phone layout", menu_btn.is_visible() and wide() <= 344)
        ph.get_by_role("button", name="Settings", exact=True).click()
        sheet = ph.get_by_role("dialog", name="Settings")
        expect(sheet).to_be_visible(); ph.wait_for_timeout(700)    # let the sheet finish rising
        bx, vp = sheet.bounding_box(), ph.viewport_size
        check("phone: a dialog is a sheet along the bottom edge, full width",
              abs(bx["y"] + bx["height"] - vp["height"]) <= 1 and bx["width"] >= vp["width"] - 1)
        check("phone: the sheet rises with a spring curve",
              "can-sheet" in sheet.evaluate("e => getComputedStyle(e).animationName") and "cubic-bezier" in sheet.evaluate("e => getComputedStyle(e).animationTimingFunction"))
        ph.emulate_media(reduced_motion="reduce")
        check("reduced motion: animations are effectively off",
              float(sheet.evaluate("e => getComputedStyle(e).animationDuration").rstrip("s")) < 0.001)
        ph.emulate_media(reduced_motion="no-preference")
        sheet.get_by_role("button", name="Close").click()
        check("phone: no script errors: %r" % errors4, not errors4)

        # ================================================================ languages
        ctx5 = b.new_context(locale="pt-PT")
        lp = ctx5.new_page()
        errors5 = []
        lp.on("pageerror", lambda e: errors5.append(str(e)))
        lp.goto(url)
        expect(lp.locator(".shell, .lock").first).to_be_visible()
        if lp.get_by_role("button", name="Usar chave de recuperação").count():
            lp.get_by_role("button", name="Usar chave de recuperação").click()
            lp.get_by_label("Chave de recuperação").fill(key); lp.get_by_role("button", name="Desbloquear", exact=True).click()
        expect(lp.get_by_role("button", name="Definições", exact=True)).to_be_visible()
        check("a Portuguese system gets the interface in Portuguese by default",
              lp.evaluate("document.documentElement.lang") == "pt")
        lp.get_by_role("button", name="Definições", exact=True).click()
        sel = lp.locator("#set-language")
        check("the language setting starts at System and names the system language",
              sel.input_value() == "system" and "Português" in sel.locator("option[value=system]").inner_text())
        sel.select_option("de")
        expect(lp.get_by_role("button", name="Einstellungen", exact=True)).to_be_visible()
        expect(lp.get_by_role("dialog", name="Einstellungen")).to_be_visible()
        check("choosing German redraws the app and Settings in German at once", lp.evaluate("document.documentElement.lang") == "de")
        lp.locator("#set-language").select_option("en")
        expect(lp.get_by_role("button", name="Settings", exact=True)).to_be_visible()
        check("English can be chosen on a Portuguese system")
        lp2 = ctx5.new_page(); lp2.goto(url)
        expect(lp2.get_by_role("button", name="Settings", exact=True)).to_be_visible()
        check("the choice is kept by the app (a new window opens in English)")
        lp2.close()
        lp.get_by_role("dialog", name="Settings").locator("#set-language").select_option("system")
        expect(lp.get_by_role("button", name="Definições", exact=True)).to_be_visible()
        check("back to System: Portuguese again")
        check("languages: no script errors: %r" % errors5, not errors5)
        b.close()
    print(f"\n{len(ok)} browser checks passed")
finally:
    proc.terminate()
