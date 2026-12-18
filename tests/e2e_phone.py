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

        check("phone: no script errors: %r" % errors, not errors)
        b.close()
finally:
    proc.terminate()
print("\n%d phone checks passed" % len(ok))
