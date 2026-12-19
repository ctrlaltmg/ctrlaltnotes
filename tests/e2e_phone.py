# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Browser end-to-end test of the phone app's own behaviour: the live-preview editor (the note
stays formatted, the block being edited shows its Markdown), the formatting bar on the keyboard,
swiping the sidebar open and closed, and the "Lock when leaving the app" setting. The test host
runs with --phone, in a phone-size touch screen; real touches are sent through Chromium.

Run:  cargo build -p ctrlaltnotes-test-host && python3 tests/e2e_phone.py target/debug/ctrlaltnotes-test-host
"""
import os, re, subprocess, sys, tempfile
from playwright.sync_api import sync_playwright, expect

BIN = sys.argv[1]
PW = "Tangerine Lantern Walrus Quartz 92"
tmp = tempfile.mkdtemp()
proc = subprocess.Popen([BIN, "--vault", tmp + "/vault", "--phone"], stdout=subprocess.PIPE, text=True,
                        env={**os.environ, "CTRLALTNOTES_TEST_HOST": "1"})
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

BODY = "# Trip\n\nPack the **red** bag today.\n\n- [ ] passport\n- [x] tickets\n\n\nLast line."

try:
    with sync_playwright() as p:
        b = p.chromium.launch()
        ctx = b.new_context(viewport={"width": 390, "height": 844}, is_mobile=True, has_touch=True)
        ph = ctx.new_page()
        errors = []
        ph.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)
        ph.on("pageerror", lambda e: errors.append(str(e)))
        cdp = ctx.new_cdp_session(ph)

        def touch(points, end=True, pause=0.0):
            """A finger along `points` [(x, y), ...]: real touch events, as a phone sends them."""
            cdp.send("Input.dispatchTouchEvent", {"type": "touchStart", "touchPoints": [{"x": points[0][0], "y": points[0][1]}]})
            for x, y in points[1:]:
                if pause: ph.wait_for_timeout(pause * 1000)
                cdp.send("Input.dispatchTouchEvent", {"type": "touchMove", "touchPoints": [{"x": x, "y": y}]})
            if end:
                cdp.send("Input.dispatchTouchEvent", {"type": "touchEnd", "touchPoints": []})

        def swipe(x0, x1, y=420, steps=8, pause=0.0):
            touch([(x0 + (x1 - x0) * k / steps, y) for k in range(steps + 1)], pause=pause)

        def armed():
            """Wait until the page has its history entry for Back (the strict CSP rules out wait_for_function)."""
            for _ in range(50):
                if ph.evaluate("() => !!(history.state && history.state.layer === 1)"): return
                ph.wait_for_timeout(50)
            raise AssertionError("no history entry for Back")

        def body():
            return ph.evaluate("(id) => window.CAN.call('get_note', {id}).then(n => n.body)", note)

        ph.goto(url)
        expect(ph.get_by_role("heading", name="Choose your language")).to_be_visible()
        ph.evaluate("(pw) => window.CAN.call('create_vault', {password: pw})", PW)
        note = ph.evaluate("(b) => window.CAN.call('create_note', {title: 'Trip', body: b}).then(r => r.id)", BODY)
        ph.evaluate("() => window.CAN.call('set_settings', {start_note: 'last'})")
        ph.goto("about:blank"); ph.goto(url)                 # the page drops its key from the address once loaded
        if ph.get_by_label("Password").count():                       # the vault may still be open
            ph.get_by_label("Password").fill(PW); ph.get_by_role("button", name="Unlock", exact=True).click()
        expect(ph.get_by_label("Title")).to_have_value("Trip")
        check("phone: the app knows it is a phone", ph.evaluate("document.documentElement.classList.contains('phone')"))

        # ---------------------------------------------------------------- no Menu or Preview button; the swipe is taught once
        check("no Preview button: the note is always formatted", ph.get_by_role("button", name="Preview", exact=True).count() == 0)
        mb = ph.locator(".menu-btn").bounding_box()
        check("no Menu button on screen (it stays for screen readers)", mb is not None and mb["width"] <= 1 and ph.locator(".menu-btn").get_attribute("aria-label") == "Toggle navigation")
        expect(ph.locator(".swipehint")).to_have_text(re.compile("Swipe right for your notes"))
        check("the first time, a hint says to swipe right and the drawer peeks out", ph.evaluate("document.querySelector('.shell').classList.contains('peek')"))

        # ---------------------------------------------------------------- live preview
        check("the note is shown formatted, with no side-by-side preview and no Markdown field",
              ph.locator(".lp").count() == 1 and ph.locator(".split").count() == 0 and ph.locator("textarea").count() == 0)
        check("each block is formatted on its own", ph.locator(".lp .lpb").count() == 4 and ph.locator(".lp h1").inner_text() == "Trip"
              and ph.locator(".lp strong").inner_text() == "red")
        para = ph.locator(".lpb", has_text="Pack the")
        bx = para.bounding_box()
        ph.touchscreen.tap(bx["x"] + bx["width"] - 4, bx["y"] + bx["height"] / 2)
        ed = ph.locator("textarea.lped")
        expect(ed).to_have_count(1)
        check("tapping a paragraph shows only its Markdown", ed.input_value() == "Pack the **red** bag today." and ph.locator(".lp h1").count() == 1)
        check("the keyboard bar shows while writing", ph.evaluate("document.documentElement.classList.contains('typing')"))
        ed.press("End"); ph.keyboard.type(" Now.")
        h1 = ph.locator(".lp h1").bounding_box()
        ph.touchscreen.tap(h1["x"] + 10, h1["y"] + h1["height"] / 2)
        expect(ph.locator("textarea.lped")).to_have_value("# Trip")
        expect(ph.locator(".lp strong")).to_have_text("red")
        check("moving to another block formats the one left", ph.locator(".lpb", has_text="bag today. Now.").count() == 1)
        ph.wait_for_timeout(1200)
        check("blank lines and everything else are kept exactly", body() == BODY.replace("today.", "today. Now."))

        # the formatting bar works on the block being edited
        ph.locator("textarea.lped").evaluate("t => t.setSelectionRange(2, 6)")
        ph.get_by_role("button", name="Bold (Ctrl/Cmd+B)").click()
        expect(ph.locator("textarea.lped")).to_have_value("# **Trip**")
        check("the formatting bar applies to the block being edited")
        ph.get_by_role("button", name="Done", exact=True).click()
        expect(ph.locator("textarea.lped")).to_have_count(0)
        expect(ph.locator("html")).not_to_have_class(re.compile(r"\btyping\b"))   # the bar slides away
        check("Done puts the keyboard away and formats the block", ph.locator(".lp h1 strong").inner_text() == "Trip")

        # tasks tick in place
        ph.locator(".lp li.task input").first.click()
        ph.wait_for_timeout(1200)
        check("ticking a task changes only that line", "- [x] passport\n- [x] tickets" in body() and ph.locator("textarea.lped").count() == 0)

        # an empty block of text at the end: tap below the note to write there
        tail = ph.locator(".lptail").bounding_box()
        ph.touchscreen.tap(tail["x"] + 30, tail["y"] + 20)
        expect(ph.locator("textarea.lped")).to_have_value("Last line.")
        ph.keyboard.type("\n\nA new paragraph")
        ph.get_by_role("button", name="Done", exact=True).click()
        expect(ph.locator(".lpb", has_text="A new paragraph")).to_have_count(1)
        check("tapping below the note writes at its end; a blank line starts a new block", ph.locator(".lp .lpb").count() == 5)

        # ---------------------------------------------------------------- swipe the sidebar
        menu_btn = ph.locator(".menu-btn")
        expect(menu_btn).to_have_attribute("aria-expanded", "false")
        swipe(30, 300)
        expect(menu_btn).to_have_attribute("aria-expanded", "true")
        check("swiping right opens the sidebar")
        check("once swiped, the hint never shows again", ph.evaluate("localStorage.getItem('can.swiped')") == "1" and ph.locator(".swipehint").count() == 0)
        swipe(300, 40)
        expect(menu_btn).to_have_attribute("aria-expanded", "false")
        check("swiping left closes it")
        swipe(60, 120, steps=6, pause=0.05)                            # 60 px in 0.3 s: slow
        expect(menu_btn).to_have_attribute("aria-expanded", "false")
        check("a short slow drag springs back closed")
        touch([(40, 420), (70, 421), (130, 422), (175, 422)])          # a quick flick: fast, not far
        expect(menu_btn).to_have_attribute("aria-expanded", "true")
        check("a quick flick is enough")
        swipe(300, 40)
        touch([(200, 600), (203, 520), (205, 420), (206, 300)])           # scrolling the note
        expect(menu_btn).to_have_attribute("aria-expanded", "false")
        check("scrolling up and down never opens it")
        check("the drawer keeps no leftover drag position", ph.evaluate("document.querySelector('aside').style.transform") == "")

        # ---------------------------------------------------------------- lock when leaving the app
        ph.get_by_role("button", name="Settings").click()
        sel = ph.locator("#set-leave_lock")
        expect(sel).to_be_visible()
        check("Settings offer “Lock when leaving the app”, Immediately by default", sel.input_value() == "0")
        sel.select_option("60")
        ph.wait_for_timeout(300)
        check("the choice is saved", ph.evaluate("window.CAN.call('status').then(s => s.settings.leave_lock)") == 60)
        check("phone wording for live preview", ph.get_by_text("tap a paragraph to edit its Markdown").count() == 1)
        armed()
        ph.go_back()                                                   # Android's Back
        expect(ph.locator(".ov")).to_have_count(0)
        check("Back closes Settings and stays in the app", ph.get_by_label("Title").count() == 1)
        swipe(60, 300)
        expect(menu_btn).to_have_attribute("aria-expanded", "true")
        armed()
        ph.go_back()
        expect(menu_btn).to_have_attribute("aria-expanded", "false")
        check("Back closes the sidebar", ph.get_by_label("Title").count() == 1)

        # ---------------------------------------------------------------- no note open: the way forward is on screen
        ph.evaluate("() => window.CAN.call('set_settings', {start_note: 'blank'})")
        ph.goto("about:blank"); ph.goto(url)
        if ph.get_by_label("Password").count():
            ph.get_by_label("Password").fill(PW); ph.get_by_role("button", name="Unlock", exact=True).click()
        expect(ph.get_by_role("button", name="New note", exact=True)).to_be_visible()
        check("with no note open, a phone shows New note and Show all notes",
              ph.get_by_role("button", name="Show all notes").is_visible())
        ph.get_by_role("button", name="Show all notes").click()
        expect(menu_btn).to_have_attribute("aria-expanded", "true")
        armed(); ph.go_back(); expect(menu_btn).to_have_attribute("aria-expanded", "false")
        ph.get_by_role("button", name="New note", exact=True).click()
        ph.get_by_role("textbox", name="Note title").fill("Groceries"); ph.get_by_role("button", name="OK").click()
        expect(ph.locator("#doc").get_by_label("Title")).to_have_value("Groceries")
        check("New note opens a new note")
        check("an empty note says where to write, and waits for a tap (iOS needs the tap for the keyboard)",
              ph.locator("textarea.lped").count() == 0 and ph.locator(".lptail").get_attribute("data-hint") == "Write in Markdown…"
              and ph.evaluate("() => getComputedStyle(document.querySelector('.lptail'), '::before').content").strip('"') == "Write in Markdown…")
        ph.locator(".lptail").tap()
        expect(ph.locator("textarea.lped")).to_be_focused()
        ph.keyboard.type("milk")
        ph.locator(".lptail").tap()                                    # a second tap below keeps writing there
        expect(ph.locator("textarea.lped")).to_be_focused()
        ph.keyboard.type(" and eggs")
        ph.get_by_role("button", name="Done").click()
        expect(ph.locator(".lpb")).to_have_text("milk and eggs")
        check("tapping an empty note writes in it")

        # ---------------------------------------------------------------- drawing
        def tap_to_edit(block):
            """Tap a block to edit it. Right after Back closes an overlay, a slow browser (Windows
            under emulation) can drop a tap without a click: wait for the editor, not a fixed time."""
            for _ in range(10):
                block.tap()
                for _ in range(6):
                    if ph.locator("textarea.lped").count(): return
                    ph.wait_for_timeout(50)
            raise AssertionError("tapping the block never opened the editor")

        def canvas_box():
            expect(ph.locator(".ov.draw canvas")).to_be_visible()
            ph.wait_for_timeout(100)
            return ph.locator(".ov.draw canvas").bounding_box()

        def pen(points, force=0.6, page=None):
            """An Apple Pencil / stylus along `points`: pen pointer events with pressure."""
            c = cdp if page is None else page
            c.send("Input.dispatchMouseEvent", {"type": "mousePressed", "x": points[0][0], "y": points[0][1], "button": "left", "clickCount": 1, "pointerType": "pen", "force": force})
            for k, (x, y) in enumerate(points[1:]):
                c.send("Input.dispatchMouseEvent", {"type": "mouseMoved", "x": x, "y": y, "button": "left", "buttons": 1, "pointerType": "pen", "force": min(1, force + k * 0.05)})
            c.send("Input.dispatchMouseEvent", {"type": "mouseReleased", "x": points[-1][0], "y": points[-1][1], "button": "left", "clickCount": 1, "pointerType": "pen", "force": 0})

        sketch = None
        for _ in range(40):                                  # the note just written, once saved
            sketch = ph.evaluate("() => window.CAN.call('search', {query: 'milk and eggs'}).then(r => r.length ? r[0].id : null)")
            if sketch: break
            ph.wait_for_timeout(100)

        def sbody():
            return ph.evaluate("(id) => window.CAN.call('get_note', {id}).then(n => n.body)", sketch)

        def strokes(want=None):
            """The saved strokes' colour, width and pen flag (waiting for the save, at most 3 s)."""
            for _ in range(30):
                got = [l.rsplit(" ", 1)[0] for l in re.findall(r"^[kbrgo] [0-9.]+ [p-] \S+$", sbody(), re.M)]
                if want is None or got == want: return got
                ph.wait_for_timeout(100)
            return got

        ph.locator(".lpb").first.tap()
        expect(ph.locator("textarea.lped")).to_be_focused()
        expect(ph.get_by_role("button", name="Add a drawing")).to_be_visible()
        check("the keyboard's bar starts with Add a drawing",
              ph.locator(".tbar .tscroll button").first.get_attribute("aria-label") == "Add a drawing")
        ph.get_by_role("button", name="Add a drawing").click()
        cb = canvas_box()
        check("a drawing opens full screen, taller than wide on a phone held upright",
              cb["height"] > cb["width"] and ph.locator("textarea.lped").count() == 0)
        x0, y0 = cb["x"] + 30, cb["y"] + 40
        touch([(x0 + k * 12, y0 + k * 6) for k in range(12)])
        ph.get_by_role("button", name="Blue", exact=True).click()
        pen([(x0 + k * 10, y0 + 150 + (k % 3) * 8) for k in range(15)])
        touch([(x0, y0 + 300), (x0 + 150, y0 + 320), (x0 + 200, y0 + 340)])      # a palm once a pen was used
        ph.locator(".ov.draw .ddone").click()
        expect(ph.locator(".ov.draw")).to_have_count(0)
        st = strokes(["k 6 -", "b 6 p"])
        check("a finger draws a line, a pen draws with pressure: %r" % st, st == ["k 6 -", "b 6 p"])
        check("after a pen, a resting palm draws nothing", len(st) == 2)
        fig = ph.locator("figure.ink")
        expect(fig).to_be_visible()
        check("the live preview shows the drawing as drawn", fig.locator("path").count() == 2 and fig.locator("path").nth(1).get_attribute("class") == "ink-b")
        check("the drawing goes below the line being written, after a blank line",
              re.fullmatch(r"milk and eggs\n\n```drawing\nv1 1000 1300 [0-9a-f]{8}\n[\s\S]*\n```\n", sbody()) is not None)

        fig.tap()
        cb = canvas_box()
        check("tapping a drawing opens it to draw, not its Markdown", ph.locator("textarea.lped").count() == 0)
        ph.get_by_role("button", name="Thick", exact=True).click(); ph.get_by_role("button", name="Red", exact=True).click()
        at = lambda fx, fy: (cb["x"] + cb["width"] * fx, cb["y"] + cb["height"] * fy)
        touch([at(0.6, 0.7), at(0.7, 0.8)])                 # a finger: no ink after a pen was seen
        pen([at(0.6, 0.7), at(0.65, 0.75), at(0.7, 0.8)])
        ph.get_by_role("button", name="Undo", exact=True).click()
        ph.get_by_role("button", name="Redo", exact=True).click()
        ph.get_by_role("button", name="Eraser", exact=True).click()
        pen([(x0 + 20, y0 + 130 + k * 12) for k in range(6)])          # across the blue line
        check("undo, redo and the eraser change the strokes", ph.evaluate("document.querySelector('.dbtn[aria-label=Undo]').disabled") is False)
        # Android's Back closes the drawing and keeps it
        armed()
        ph.go_back()
        expect(ph.locator(".ov.draw")).to_have_count(0)
        st = strokes(["k 6 -", "r 12 p"])
        check("Back keeps the drawing: blue erased, red thick added: %r" % st, st == ["k 6 -", "r 12 p"])

        # a note's menu open, then a tap on the drawing: the menu closes, it does not stay over the drawing
        # right after Back closes an overlay, a slow browser (an emulated x64 one) can drop the tap:
        # tap again only while no menu is open, so a second tap never closes it
        for _ in range(10):
            ph.locator(".nbar button[aria-label=\"Note actions\"]").tap()
            for _ in range(10):
                if ph.locator(".menu").count(): break
                ph.wait_for_timeout(100)
            if ph.locator(".menu").count(): break
        expect(ph.locator(".menu")).to_have_count(1)
        d, m = ph.locator("[data-ink].edit").first.bounding_box(), ph.locator(".menu").bounding_box()
        below = m["y"] + m["height"] + 10                       # a part of the drawing the menu leaves visible
        y = below if below < d["y"] + d["height"] - 5 else d["y"] + 5
        x = d["x"] + 10 if d["x"] + 10 < m["x"] else d["x"] + d["width"] - 10
        touch([(x, y)])
        expect(ph.locator(".ov.draw")).to_have_count(1)
        check("tapping a drawing closes an open menu", ph.locator(".menu").count() == 0)
        ph.locator(".ov.draw .ddone").click()
        expect(ph.locator(".ov.draw")).to_have_count(0)

        # a new drawing closed empty leaves nothing behind
        before = sbody()
        tap_to_edit(ph.locator(".lpb").first)
        ph.get_by_role("button", name="Add a drawing").click(); canvas_box()
        check("Convert to text is hidden where the device cannot do it", ph.get_by_role("button", name="Convert to text", exact=True).count() == 0)
        ph.locator(".ov.draw .ddone").click()
        expect(ph.locator(".ov.draw")).to_have_count(0)
        ph.wait_for_timeout(900)
        after = sbody()
        check("an empty new drawing is removed when closed: %r" % after[len(before) - 40:], after == before)

        # a fold while editing (iPhone Duo, Android foldables): the paragraph being edited is
        # measured again for its new width, so none of its lines are hidden
        ph.set_viewport_size({"width": 820, "height": 844})
        small = ph.evaluate("() => [...document.querySelectorAll('input:not([type=checkbox]),textarea,select')].filter(e => parseFloat(getComputedStyle(e).fontSize) < 16).map(e => e.outerHTML.slice(0, 60))")
        check("a wide touch screen: no field under 16px, so iOS never zooms into one (%s)" % small, not small)
        # a dialog on the wide layout sits in the space above the keyboard (--kb is its height)
        # (a stylesheet, as the app sets --kb itself from the real keyboard on every viewport event)
        ph.evaluate("() => { const k = new CSSStyleSheet(); k.replaceSync('html{--kb:400px!important}'); document.adoptedStyleSheets = [k]; }")
        ph.locator(".sfoot .newbtn").click()
        ph.get_by_role("menuitem", name="New note").click()
        expect(ph.locator(".ov .dlg input")).to_be_visible()
        ph.wait_for_timeout(400)                                      # the padding eases in
        box = ph.locator(".ov .dlg").bounding_box()
        check("a wide touch screen: a dialog stays above the keyboard (bottom %d of 444)" % (box["y"] + box["height"]), box["y"] + box["height"] <= 844 - 400)
        ph.get_by_role("button", name="Cancel").click()
        expect(ph.locator(".ov")).to_have_count(0)
        ph.evaluate("() => { document.adoptedStyleSheets = []; }")
        tap_to_edit(ph.locator(".lpb").first)
        ed = ph.locator("textarea.lped")
        ed.evaluate("t => { t.value += ' and a long tail that only wraps once the screen folds shut'; t.dispatchEvent(new Event('input', {bubbles: true})); }")
        ph.set_viewport_size({"width": 390, "height": 844})
        ph.wait_for_timeout(500)
        hidden = ed.evaluate("t => t.scrollHeight - t.clientHeight")
        check("folding while editing keeps every line of the paragraph in view (%d px hidden)" % hidden, hidden <= 1)
        ed.evaluate("t => t.blur()")
        expect(ph.locator("textarea.lped")).to_have_count(0)

        # ---------------------------------------------------------------- a tablet: the wide layout, still touch
        ph.evaluate("() => window.CAN.call('set_settings', {start_note: 'blank'})")
        tab = b.new_context(viewport={"width": 834, "height": 1194}, is_mobile=True, has_touch=True).new_page()
        tab.on("pageerror", lambda e: errors.append(str(e)))
        tab.goto(url)
        if tab.get_by_label("Password").count():
            tab.get_by_label("Password").fill(PW); tab.get_by_role("button", name="Unlock", exact=True).click()
        expect(tab.get_by_role("button", name="New note", exact=True)).to_be_visible()
        tab.wait_for_timeout(1200)
        check("a tablet shows the list beside the note, with New in its footer and no swipe hint",
              tab.locator("aside").is_visible() and tab.locator(".sfoot .newbtn").is_visible()
              and tab.locator(".swipehint").count() == 0 and not tab.get_by_role("button", name="Show all notes").is_visible())
        tab.context.close()

        # ---------------------------------------------------------------- an iPad: handwriting to text
        # the app shell answers recognize_ink on iPhone and iPad (Apple Vision, on the device);
        # here a stand-in answers it, and records what the page sent
        ipad = b.new_context(viewport={"width": 834, "height": 1194}, is_mobile=True, has_touch=True)
        ipad.add_init_script("""
          let can; window.__ink = [];
          Object.defineProperty(window, 'CAN', { configurable: true, get: () => can, set: (v) => {
            const call = v.call;
            v.call = (c, a) => c === 'recognize_ink' ? (window.__ink.push(a), Promise.resolve({ text: 'buy milk\\nand eggs' }))
              : call(c, a).then((r) => (c === 'status' ? { ...r, ink_text: true } : r));
            can = v; } });""")
        ip = ipad.new_page()
        ip.on("pageerror", lambda e: errors.append(str(e)))
        icdp = ipad.new_cdp_session(ip)
        ip.goto(url)
        if ip.get_by_label("Password").count():
            ip.get_by_label("Password").fill(PW); ip.get_by_role("button", name="Unlock", exact=True).click()
        title = ip.evaluate("(id) => window.CAN.call('get_note', {id}).then(n => n.title)", sketch) or "Untitled"
        ip.locator(".tree .row", has_text=title).first.click()
        fig = ip.locator("figure.ink")
        expect(fig).to_be_visible()
        fig.tap()
        expect(ip.locator(".ov.draw canvas")).to_be_visible(); ip.wait_for_timeout(100)
        cb = ip.locator(".ov.draw canvas").bounding_box()
        check("an iPad's drawing keeps its proportions", abs(cb["width"] / cb["height"] - 1000 / 1300) < 0.02)
        ip.get_by_role("button", name="Select", exact=True).click()
        pen([(cb["x"] + 2, cb["y"] + 2), (cb["x"] + cb["width"] * 0.3, cb["y"] + cb["height"] * 0.3)], page=icdp)
        expect(ip.get_by_role("button", name="Delete selection", exact=True)).to_be_visible()
        ip.get_by_role("button", name="Convert to text", exact=True).click()
        expect(ip.get_by_label("Recognised text")).to_have_value("buy milk\nand eggs")
        sent = ip.evaluate("window.__ink")
        check("the selection goes to the device's recognizer as a PNG, with the language",
              len(sent) == 1 and sent[0]["image"].startswith("iVBORw0KGgo") and sent[0]["lang"] == "en")
        ip.get_by_label("Recognised text").fill("buy oat milk\nand eggs")
        ip.get_by_role("button", name="Add text", exact=True).click()
        expect(ip.locator(".ov")).to_have_count(0)
        expect(ip.locator(".lpb", has_text="buy oat milk")).to_be_visible()
        ip.wait_for_timeout(900)
        nb = ip.evaluate("(id) => window.CAN.call('get_note', {id}).then(n => n.body)", sketch)
        check("the text goes below the drawing, and the drawing stays", re.search(r"\n```\n\nbuy oat milk", nb) is not None and "```drawing" in nb)
        check("each recognised line stays a line (hard line break)", "buy oat milk\\\nand eggs" in nb)
        ipad.close()

        check("phone: no script errors: %r" % errors, not errors)
        b.close()
finally:
    proc.terminate()
print("\n%d phone checks passed" % len(ok))
