#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Keeps docs/translations/template.json in step with the interface text.

Every visible string in ui/ goes through tr('English text'); this lists them all. Run by
scripts/check.sh as `--check` (fails if the template is out of date or a tr() call has no plain
string). After changing interface text: python3 scripts/ui-strings.py --write"""
import json, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TEMPLATE = ROOT / "docs/translations/template.json"
LIT = r"'((?:\\.|[^'\\\n])*)'"


def strings():
    found, bad = set(), []
    for f in sorted((ROOT / "ui").glob("*.js")):
        src = f.read_text(encoding="utf-8")
        if "from './i18n.js'" not in src:
            continue
        for m in re.finditer(r"(?<![\w$.])tr\(", src):
            lit = re.match(LIT + r"\s*[,)]", src[m.end():])
            line = src.count("\n", 0, m.start()) + 1
            if not lit:
                bad.append(f"{f.name}:{line}: tr() needs the English text as a plain '...' string")
                continue
            text = lit.group(1).encode().decode("unicode_escape").encode("latin-1").decode("utf-8")
            if text != text.strip() or not text:
                bad.append(f"{f.name}:{line}: {text!r} starts or ends with a space (put spacing outside tr())")
            found.add(text)
    return sorted(found), bad


def render(texts):
    return json.dumps({t: "" for t in texts}, ensure_ascii=False, indent=1) + "\n"


def main():
    texts, bad = strings()
    if bad:
        print("\n".join(bad)); sys.exit(1)
    want = render(texts)
    if "--write" in sys.argv:
        TEMPLATE.write_text(want, encoding="utf-8"); print(f"{len(texts)} strings written to {TEMPLATE.relative_to(ROOT)}")
        return
    have = TEMPLATE.read_text(encoding="utf-8") if TEMPLATE.exists() else ""
    if have != want:
        old = set(json.loads(have)) if have else set()
        for t in sorted(set(texts) - old): print("new:     ", t)
        for t in sorted(old - set(texts)): print("removed: ", t)
        print("docs/translations/template.json is out of date: python3 scripts/ui-strings.py --write"); sys.exit(1)
    print(f"{len(texts)} interface strings, all in the translation template")


if __name__ == "__main__":
    main()
