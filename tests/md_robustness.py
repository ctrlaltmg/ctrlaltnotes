# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Pentest regression (F-08, F-17): the Markdown renderer must stay fast and must not throw on
adversarial notes. Runs md.js in headless Chromium: python3 tests/md_robustness.py"""
import os
import pathlib, sys, time
from playwright.sync_api import sync_playwright

UI = pathlib.Path(__file__).resolve().parent.parent / "ui"
SRC = (UI / "md.js").read_text(encoding="utf-8")
VIZ = (UI / "viz.js").read_text(encoding="utf-8")   # charts, flowcharts, math
CASES = {
    "heading_spaces_hash": "#" + " " * 20000 + "x" + "#" * 20000 + " ",
    "heading_hash_space_mix": "# " + "# " * 20000 + "x",
    "backtick_run": "`" * 50000,
    "backtick_odd": "`a" * 20000,
    "stars": "*a " * 30000,
    "underscores": "_a" * 30000,
    "brackets": "[a](" * 20000,
    "deep_blockquote": ">" * 20000 + " x",
    "deep_blockquote_lines": "\n".join([">" * 500] * 40),
    "table_bomb": "|" + "a|" * 5000 + "\n|" + "-|" * 5000 + "\n" + ("|x" * 5000 + "|\n") * 20,
    "hr_spaces": "- " * 20000 + "x",
    "huge_note": ("**bold** text _it_ `c`\n\n" * 40000),
    "nested_emph": "*" * 3000 + "a" + "*" * 3000,
    "list_bomb": "\n".join(["  " * i + "- x" for i in range(3000)]),
    # roadmap syntax: tags, [[links]], $math$, ```chart / ```flow blocks
    "tag_bomb": "#a " * 40000,
    "tag_long": "#" + "a" * 100000,
    "wiki_open": "[[" * 40000,
    "wiki_many": "[[note]] " * 30000,
    "dollar_run": "$" * 60000,
    "dollar_pairs": "$a$ " * 30000,
    "math_nesting": "$" + "{" * 3000 + "x" + "}" * 3000 + "$",
    "math_frac_bomb": "$$\n" + "\\frac{" * 2000 + "1" + "}{2}" * 2000 + "\n$$",
    "chart_rows": "```chart\n" + "\n".join("r%d: %d, %d" % (i, i, -i) for i in range(5000)) + "\n```",
    "chart_values": "```chart\nx: " + ",".join(["1e308"] * 20000) + "\n```",
    "chart_blocks": "```chart\na: 1\n```\n" * 2000,
    "flow_cycle": "```flow\n" + "\n".join("n%d -> n%d -> n%d" % (i, (i + 1) % 60, (i * 7) % 60) for i in range(300)) + "\n```",
    "flow_chain": "```flow\n" + " -> ".join("x%d" % i for i in range(5000)) + "\n```",
    "attachment_refs": "![a](attachment:" + "0" * 32 + ") " * 20000,
}
# Catches renderers that blow up on hostile input (seconds even on a fast machine). Emulated build
# machines (the Windows VM and the Linux container on Apple silicon run x86_64 under emulation, about
# 10x slower) set CAN_SLOW_FACTOR; real hardware and CI keep the plain budget.
BUDGET_MS = 4000 * float(os.environ.get("CAN_SLOW_FACTOR", "1"))

with sync_playwright() as p:
    b = p.chromium.launch()
    page = b.new_page()
    page.set_content("<body></body>")
    page.add_script_tag(content=VIZ)
    page.add_script_tag(content=SRC)
    bad = 0
    for name, text in CASES.items():
        t0 = time.time()
        res = page.evaluate(
            """(t) => { try { const f = window.renderMarkdown(t); return {ok: true, n: f.childNodes.length}; }
                        catch (e) { return {ok: false, err: String(e)}; } }""", text)
        ms = (time.time() - t0) * 1000
        ok = res["ok"] and ms < BUDGET_MS
        bad += not ok
        print(("PASS" if ok else "FAIL"), name, f"{ms:.0f}ms", res.get("err", ""))
    # random documents mixing every piece of syntax (seeded, so a failure can be replayed)
    res = page.evaluate("""() => {
        let seed = 20261204; const rnd = (n) => { seed = (seed * 1103515245 + 12345) >>> 0; return seed % n; };
        const P = ['# ', '## ', '\\n', '\\n\\n', '  \\n', '\\\\\\n', '- ', '  - ', '    - ', '1. ', '7) ', '- [ ] ', '- [x] ', '> ', '>> ', '> [!NOTE] ', '> [!warning]',
                   '```', '```chart\\n', '```flow\\n', '~~~', '    ', '|', '|---|', ':-:', '---', '***', '___', '===', '*', '**', '***', '_', '__', '~~', '++', '==', '`', '``',
                   '\\\\', '\\\\*', '\\\\$', '$', '$$', '[', ']', '(', ')', '[[', ']]', '[^1]', '[^1]: ', '!', '<', '>', 'https://example.com/a_b', 'http://x.example',
                   'javascript:alert(1)', 'data:text/html,x', 'mailto:a@b.c?bcc=d', 'attachment:' + '0'.repeat(32), '#tag', '#', '{', '}', '^', '_', '\\\\frac', '\\\\begin{pmatrix}',
                   '\\\\end{pmatrix}', '&', '\\\\\\\\', '\\\\sum', '\\\\mathbb{R}', '->', '-->', '==>', '(a)', '{b}', '((c))', '[/d/]', 'type: donut', 'stacked: yes', 'x: 1, 2', 'direction: LR',
                   'word', 'two words', 'é', '😀', '<script>alert(1)</script>', '<img src=x onerror=alert(1)>', '"', "'", '\\t'];
        const bad = []; let slow = 0;
        for (let k = 0; k < 500; k++) {
            let t = ''; const n = 5 + rnd(120);
            for (let j = 0; j < n; j++) t += P[rnd(P.length)];
            const t0 = performance.now();
            try {
                const d = document.createElement('div'); d.append(window.renderMarkdown(t));
                if (d.querySelector('[style],script,iframe,object,embed,foreignObject,img')) bad.push([k, 'unsafe element', t]);
                for (const a of d.querySelectorAll('[href]')) if (!/^(https?:|mailto:[^?#]*$|#$)/.test(a.getAttribute('href'))) bad.push([k, 'unsafe href ' + a.getAttribute('href'), t]);
                for (const e of d.querySelectorAll('*')) for (const at of e.getAttributeNames()) if (/^on/i.test(at)) bad.push([k, 'event attribute', t]);
            } catch (e) { bad.push([k, String(e), t]); }
            slow = Math.max(slow, performance.now() - t0);
        }
        return { bad: bad.slice(0, 3), n: bad.length, slow: Math.round(slow) };
    }""")
    ok = res["n"] == 0 and res["slow"] < BUDGET_MS; bad += not ok
    print(("PASS" if ok else "FAIL"), "500 random documents: no error, nothing unsafe, slowest %d ms" % res["slow"], res["bad"] if res["n"] else "")
    # attachments only through the caller's resolver; never a remote or data: image
    res = page.evaluate("""() => { const f = window.renderMarkdown('![x](https://tracker.example/p.png) ![y](data:image/png;base64,AA) ![z](attachment:' + 'a'.repeat(32) + ')');
                                   const d = document.createElement('div'); d.append(f); return d.querySelectorAll('img').length; }""")
    ok = res == 0; bad += not ok
    print(("PASS" if ok else "FAIL"), "no image is loaded without the app's attachment resolver")
    res = page.evaluate("""() => { const d = document.createElement('div'); d.append(window.renderMarkdown('```chart\\na: 1\\nb: 2\\n```\\n```flow\\nA -> B\\n```\\n$x^2$'));
                                   return [d.querySelectorAll('[style]').length, d.querySelectorAll('script,foreignObject,iframe').length, d.querySelectorAll('svg').length]; }""")
    ok = res[0] == 0 and res[1] == 0 and res[2] == 2; bad += not ok
    print(("PASS" if ok else "FAIL"), "charts and flowcharts: no inline styles, no scripts", res)
    # F-17 mailto query is stripped, scripts/data urls are refused
    for u, want in [("mailto:a@b.com?bcc=evil@x.com&body=hi", "mailto:a@b.com"),
                    ("javascript:alert(1)", None), ("data:text/html,x", None),
                    ("https://example.com/a?b=c", "https://example.com/a?b=c")]:
        got = page.evaluate("(u) => window.safeHref(u)", u)
        ok = got == want
        bad += not ok
        print(("PASS" if ok else "FAIL"), "safeHref", u, "->", got)
    b.close()
sys.exit(1 if bad else 0)
