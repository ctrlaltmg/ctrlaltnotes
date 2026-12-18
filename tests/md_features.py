# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Every Markdown construct the preview supports renders to the right structure, and charts,
flowcharts and math produce the expected drawing. Runs md.js and viz.js in headless Chromium:
python3 tests/md_features.py"""
import pathlib, sys
from playwright.sync_api import sync_playwright

UI = pathlib.Path(__file__).resolve().parent.parent / "ui"

# (name, markdown, JavaScript expression over the rendered element `d` that must be true)
CASES = [
    ("ATX headings 1-6", "# a\n## b\n### c\n#### d\n##### e\n###### f", "[...d.children].map(e=>e.tagName).join()=='H1,H2,H3,H4,H5,H6'"),
    ("closing hashes are dropped", "## Title ##", "d.querySelector('h2').textContent=='Title'"),
    ("setext headings", "Big\n===\n\nSmall\n---", "d.querySelector('h1').textContent=='Big' && d.querySelector('h2').textContent=='Small'"),
    ("paragraphs split on blank lines", "one\ntwo\n\nthree", "d.querySelectorAll('p').length==2"),
    ("hard line break (two spaces)", "a  \nb", "d.querySelectorAll('p br').length==1"),
    ("hard line break (backslash)", "a\\\nb", "d.querySelectorAll('p br').length==1"),
    ("bold, italic, both", "**b** *i* _j_ __k__ ***bi***", "d.querySelectorAll('strong').length==3 && d.querySelectorAll('em').length==3 && d.querySelector('strong > em').textContent=='bi'"),
    ("intraword underscores stay text", "snake_case_name", "!d.querySelector('em') && d.textContent=='snake_case_name'"),
    ("strike, underline, highlight", "~~s~~ ++u++ ==h==", "d.querySelector('del').textContent=='s' && d.querySelector('u').textContent=='u' && d.querySelector('mark').textContent=='h'"),
    ("nested emphasis", "**bold _it_**", "d.querySelector('strong em').textContent=='it'"),
    ("inline code keeps its text", "`a *b* $c$`", "d.querySelector('code').textContent=='a *b* $c$' && !d.querySelector('em,math')"),
    ("double-backtick code with a backtick", "``a ` b``", "d.querySelector('code').textContent=='a ` b'"),
    ("backslash escapes", "\\*not italic\\* \\# \\[x\\]", "!d.querySelector('em') && d.textContent=='*not italic* # [x]'"),
    ("links open safely", "[site](https://example.com)", "(a=>a.href=='https://example.com/' && a.rel.includes('noopener') && a.target=='_blank')(d.querySelector('a'))"),
    ("unsafe link schemes are refused", "[x](javascript:alert(1))", "!d.querySelector('a')"),
    ("autolink in angle brackets", "<https://example.com/a>", "d.querySelector('a').href=='https://example.com/a'"),
    ("bare URL is linked, trailing dot left out", "See https://example.com/x.", "d.querySelector('a').href=='https://example.com/x' && d.textContent.endsWith('.')"),
    ("no link inside a link", "[https://a.example](https://b.example)", "d.querySelectorAll('a').length==1"),
    ("mailto keeps only the recipient", "[m](mailto:a@b.com?bcc=x@y.z)", "d.querySelector('a').href=='mailto:a@b.com'"),
    ("remote images are never loaded", "![x](https://t.example/p.png)", "!d.querySelector('img') && d.querySelector('a').textContent=='[image: x]'"),
    ("bullet list", "- a\n- b\n* c", "d.querySelectorAll('ul').length>=1 && d.querySelectorAll('li').length==3"),
    ("numbered list keeps its start", "3. c\n4. d", "d.querySelector('ol').start==3 && d.querySelectorAll('li').length==2"),
    ("nested lists", "- a\n  - b\n    - c\n- d", "d.querySelectorAll('ul ul ul').length==1 && d.querySelector('ul').children.length==2"),
    ("numbered list inside a bullet list", "- a\n   1. one\n   2. two\n- b", "d.querySelectorAll('ul > li > ol > li').length==2"),
    ("multi-line list item", "- first line\n  continues here\n- second", "d.querySelectorAll('li').length==2 && d.querySelector('li').textContent.includes('continues')"),
    ("loose list (blank lines between items)", "- a\n\n- b", "d.querySelectorAll('ul').length==1 && d.querySelectorAll('li').length==2"),
    ("task list", "- [ ] todo\n- [x] done", "d.querySelectorAll('input[type=checkbox]').length==2 && d.querySelectorAll('input:checked').length==1 && d.querySelector('li.task')"),
    ("block quote", "> quoted\n> more", "d.querySelector('blockquote p').textContent.includes('quoted')"),
    ("nested block quote", "> a\n>> b", "d.querySelector('blockquote blockquote')"),
    ("callout with default title", "> [!NOTE]\n> Read this.", "(c=>c && c.querySelector('.callout-title').textContent=='Note' && c.textContent.includes('Read this.'))(d.querySelector('.callout-note[role=note]'))"),
    ("callout with own title", "> [!warning] Careful now\n> body", "d.querySelector('.callout-warning .callout-title').textContent=='Careful now'"),
    ("unknown callout type is a quote", "> [!nonsense]\n> x", "d.querySelector('blockquote') && !d.querySelector('.callout')"),
    ("fenced code with language", "```js\nlet a = 1;\n```", "d.querySelector('pre').dataset.lang=='js' && d.querySelector('pre code').textContent=='let a = 1;'"),
    ("tilde fence", "~~~\n**not bold**\n~~~", "d.querySelector('pre code').textContent=='**not bold**'"),
    ("longer fence contains a shorter one", "````\n```\ninside\n```\n````", "d.querySelectorAll('pre').length==1 && d.querySelector('pre').textContent.includes('```')"),
    ("indented code block", "text\n\n    code line\n    more", "d.querySelector('pre code').textContent=='code line\\nmore'"),
    ("indented line inside a paragraph is not code", "text\n    still text", "!d.querySelector('pre')"),
    ("horizontal rules", "***\n\n___\n\n- - -", "d.querySelectorAll('hr').length==3"),
    ("table with alignment", "| a | b | c |\n|:--|:-:|--:|\n| 1 | 2 | 3 |", "(t=>t && t.querySelectorAll('th').length==3 && t.querySelector('td.al-r') && t.querySelector('th.al-c'))(d.querySelector('table'))"),
    ("escaped pipe in a table", "| a |\n|---|\n| x \\| y |", "d.querySelector('td').textContent=='x | y'"),
    ("inline formatting in a table", "| a |\n|---|\n| **b** |", "d.querySelector('td strong')"),
    ("footnotes", "Text[^1] and more[^n].\n\n[^1]: First.\n[^n]: Second.", "d.querySelectorAll('sup.fnref').length==2 && d.querySelectorAll('.footnotes li').length==2 && d.querySelector('.footnotes li').textContent=='First.'"),
    ("footnote without text stays as typed", "x[^missing]", "!d.querySelector('sup') && d.textContent=='x[^missing]'"),
    ("footnote links do not touch the address", "a[^1]\n\n[^1]: b", "d.querySelector('sup a').getAttribute('href')=='#'"),
    ("#tags", "#project and #ideas/sub, not #123", "d.querySelectorAll('.tag').length==2"),
    ("[[wiki links]]", "[[Note]] [[Other|shown]]", "d.querySelectorAll('.wikilink').length==2 && d.querySelectorAll('.wikilink')[1].textContent=='shown'"),
    ("inline math", "Energy $E=mc^2$ costs $5 and $10.", "d.querySelectorAll('math').length==1 && d.querySelector('math msup')"),
    ("block math", "$$\n\\frac{a}{b}\n$$", "d.querySelector('math[display=block] mfrac')"),
    ("one-line block math", "$$x^2$$", "d.querySelector('math[display=block] msup')"),
    ("escaped dollar is text", "\\$5 \\$6", "!d.querySelector('math') && d.textContent=='$5 $6'"),
    # math
    ("matrix", "$$\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}$$", "d.querySelectorAll('mtable mtr').length==2 && d.querySelectorAll('mtd').length==4"),
    ("cases", "$$f(x)=\\begin{cases} 1 & x>0 \\\\ 0 & \\text{else} \\end{cases}$$", "d.querySelectorAll('mtr').length==2 && d.querySelector('mtext').textContent=='else'"),
    ("sum with limits above and below (display)", "$$\\sum_{i=1}^{n} i$$", "d.querySelector('munderover')"),
    ("sum with limits at the side (inline)", "$\\sum_{i=1}^{n} i$", "d.querySelector('msubsup') && !d.querySelector('munderover')"),
    ("blackboard, bold and calligraphic letters", "$\\mathbb{R} \\mathbf{v} \\mathcal{L}$", "d.textContent.includes('ℝ') && d.textContent.includes('𝐯') && d.textContent.includes('ℒ')"),
    ("accents", "$\\hat{x} \\vec{v} \\bar{y}$", "d.querySelectorAll('mover[accent=true]').length==3"),
    ("binomial", "$\\binom{n}{k}$", "d.querySelector('mfrac[linethickness=\"0\"]')"),
    ("roots", "$\\sqrt{x} \\sqrt[3]{y}$", "d.querySelector('msqrt') && d.querySelector('mroot')"),
    ("greek and symbols", "$\\alpha \\to \\infty \\leq \\nabla \\in \\mathbb{N}$", "['α','→','∞','≤','∇','∈','ℕ'].every(c=>d.textContent.includes(c))"),
    ("\\left and \\right stretch", "$\\left( \\frac{a}{b} \\right)$", "d.querySelectorAll('mo[stretchy=true]').length==2"),
    ("unknown commands stay visible", "$\\foo{x}$", "d.textContent.includes('\\\\foo')"),
    # charts
    ("bar chart", "```chart\nseries: A, B\nJan: 1, 2\nFeb: 3, 4\n```", "d.querySelectorAll('rect.viz-bar').length==4 && d.querySelector('svg title')"),
    ("stacked bars", "```chart\nstacked: yes\nseries: A, B\nJan: 1, 2\nFeb: 3, 4\n```", "d.querySelectorAll('rect.viz-bar').length==4"),
    ("horizontal bars", "```chart\ntype: hbar\nRed: 3\nBlue: 5\n```", "d.querySelectorAll('rect.viz-bar').length==2"),
    ("line chart with smooth curve", "```chart\ntype: line\na: 1\nb: 3\nc: 2\nd: 5\n```", "d.querySelector('path.viz-line').getAttribute('d').includes('C') && d.querySelectorAll('circle.viz-dot').length==4"),
    ("area chart", "```chart\ntype: area\nseries: x, y\na: 1, 2\nb: 3, 1\n```", "d.querySelectorAll('path.viz-area').length==2"),
    ("pie chart", "```chart\ntype: pie\nA: 1\nB: 3\n```", "d.querySelectorAll('.viz-slice').length==2 && d.querySelectorAll('.viz-pl').length==2"),
    ("donut chart with total", "```chart\ntype: donut\nunit: €\nA: 1\nB: 3\n```", "d.querySelectorAll('.viz-slice').length==2 && d.querySelector('.viz-big').textContent=='4€'"),
    ("value labels", "```chart\nlabels: yes\na: 1200\nb: 5\n```", "[...d.querySelectorAll('.viz-v')].map(e=>e.textContent).join()=='1.2k,5'"),
    ("chart errors are shown, not thrown", "```chart\ntype: radar\na: 1\n```", "d.querySelector('.viz-err').textContent.includes('type must be')"),
    ("long legends wrap inside the chart", "```chart\nseries: Alpha series, Beta series, Gamma series, Delta series, Epsilon series, Zeta series\na: 1,2,3,4,5,6\n```",
     "(s=>[...s.querySelectorAll('rect.c6')].every(r=>+r.getAttribute('x')+120<=560))(d.querySelector('svg'))"),
    # flowcharts
    ("flowchart shapes", "```flow\n(Start) -> {Ready?}\n{Ready?} -> [Ship] : yes\n{Ready?} -> [/Fix/] : no\n[Ship] -> ((Done))\n```",
     "d.querySelector('rect.viz-round') && d.querySelector('polygon.viz-decision') && d.querySelector('polygon.viz-io') && d.querySelector('circle.viz-circle') && d.querySelectorAll('.viz-box').length==5"),
    ("flowchart arrow styles", "```flow\nA --> B\nB ==> C\nC -> A\n```", "d.querySelector('.viz-edge.viz-dash') && d.querySelector('.viz-edge.viz-thick') && d.querySelectorAll('.viz-edge').length==3"),
    ("arrows need no spaces, and a dash inside a name is kept", "```flow\nRe-check->B-->C==>D\n```", "[...d.querySelectorAll('text.viz-t')].map(e=>e.textContent).join()=='Re-check,B,C,D' && d.querySelectorAll('.viz-dash').length==1 && d.querySelectorAll('.viz-thick').length==1"),
    ("flowchart left to right", "```flow\ndirection: LR\nA -> B -> C\n```", "(b=>+b[0].getAttribute('y')==+b[1].getAttribute('y') && +b[1].getAttribute('x')>+b[0].getAttribute('x'))(d.querySelectorAll('rect.viz-box'))"),
    ("flowchart labels on a pill", "```flow\nA -> B : yes\n```", "d.querySelector('rect.viz-lbg') && d.querySelector('.viz-elabel').textContent=='yes'"),
    ("long box names wrap", "```flow\nA very long box name that needs more than one line -> B\n```", "d.querySelectorAll('tspan').length>=3"),
    # safety over everything above
]
ALL = "\n\n".join(md for _, md, _ in CASES)

with sync_playwright() as p:
    b = p.chromium.launch()
    page = b.new_page()
    page.set_content("<body></body>")
    page.add_style_tag(content=(UI / "app.css").read_text(encoding="utf-8"))
    page.add_script_tag(content=(UI / "viz.js").read_text(encoding="utf-8"))
    page.add_script_tag(content=(UI / "md.js").read_text(encoding="utf-8"))
    bad = 0
    for name, md, expr in CASES:
        res = page.evaluate("""([md, expr]) => { try { const d = document.createElement('div'); d.className = 'md';
                                 d.append(window.renderMarkdown(md, { tag: (n) => { const s = document.createElement('span'); s.className = 'tag'; s.textContent = '#' + n; return s; } }));
                                 return !!(new Function('d', 'return (' + expr + ')'))(d); } catch (e) { return 'error: ' + e; } }""", [md, expr])
        ok = res is True
        bad += not ok
        print(("PASS" if ok else "FAIL"), name, "" if ok else res)
    # everything at once: still no inline styles, scripts or loaded images
    res = page.evaluate("""(md) => { const d = document.createElement('div'); d.append(window.renderMarkdown(md));
                             return [d.querySelectorAll('[style]').length, d.querySelectorAll('script,iframe,object,embed,foreignObject').length, d.querySelectorAll('img').length,
                                     [...d.querySelectorAll('a[href]')].filter(a => !/^(https?:|mailto:|#$)/.test(a.getAttribute('href'))).length]; }""", ALL)
    ok = res == [0, 0, 0, 0]; bad += not ok
    print(("PASS" if ok else "FAIL"), "all features together: no inline styles, scripts, images or unsafe links", res)
    print(f"\n{len(CASES) + 1 - bad} of {len(CASES) + 1} Markdown feature checks passed")
    b.close()
sys.exit(1 if bad else 0)
