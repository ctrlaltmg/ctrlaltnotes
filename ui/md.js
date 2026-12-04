/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* Minimal, XSS-safe Markdown renderer.
 * Builds DOM nodes with createElement/textContent ONLY. There is no HTML-string injection, no raw HTML
 * pass-through, no remote images (tracking), and links are limited to http(s)/mailto.
 * Extras: #tags, [[wiki links]], images attached to the note (`attachment:<id>`), ```chart and
 * ```flow blocks and $math$ (drawn by viz.js). What a tag, link or attachment does is decided
 * by the caller through `opts` (see render()); without it they are shown as plain marked text. */
(function (root) {
  'use strict';
  const el = (tag, text) => { const e = document.createElement(tag); if (text != null) e.textContent = text; return e; };

  function safeHref(u) {
    try {
      const url = new URL(u.trim());
      if (!['http:', 'https:', 'mailto:'].includes(url.protocol)) return null;
      // a mailto: link may carry ?cc=&bcc=&body= that silently addresses/pre-fills a message:
      // keep only the recipient
      if (url.protocol === 'mailto:') { url.search = ''; url.hash = ''; }
      return url.href;
    } catch (_) { return null; }
  }

  const INLINE = /\[\[([^\[\]\n|]{1,200})(?:\|([^\[\]\n]{0,200}))?\]\]|(?<![\\$\w])\$(?=[^\s$])([^$\n]{0,500}?[^\s$\\])?\$(?![\w$])|(`+)([\s\S]*?[^`])\4(?!`)|(!?)\[([^\]]*)\]\(([^)\s]*)(?:\s+"[^"]*")?\)|\*\*([\s\S]+?)\*\*|(?<![A-Za-z0-9_])__(?=\S)([\s\S]+?)(?<=\S)__(?![A-Za-z0-9_])|~~([\s\S]+?)~~|\*([^*\s][^*]*?)\*|(?<![A-Za-z0-9_])_(?=[^\s_])([^_]*?)(?<=[^\s_])_(?![A-Za-z0-9_])|\+\+(?=\S)([\s\S]+?)(?<=\S)\+\+|==(?=\S)([\s\S]+?)(?<=\S)==/;

  // Work limits: the inline regex is super-linear on adversarial input (e.g. a long run of
  // backticks), so text is processed in bounded pieces and a render has an overall budget.
  const CHUNK = 2000, MAX_SRC = 500000, MAX_BQ_DEPTH = 8, MAX_LINE = 4000, MAX_VIZ = 40;
  let budget = 0, vizLeft = 0, O = {};
  const ATTACH = /^attachment:([0-9a-f]{32})$/;

  /* Plain text, with #tags turned into chips (same rules as crates/core/src/knowledge.rs). */
  const TAG = /(^|[\s(])#([\p{L}\p{N}_\/-]{1,64})(?![\p{L}\p{N}_\/-])/gu;
  function text(parent, t) {
    if (t.indexOf('#') < 0) { parent.appendChild(document.createTextNode(t)); return; }
    let last = 0; TAG.lastIndex = 0; let mm;
    while ((mm = TAG.exec(t))) {
      let name = mm[2]; const trail = name.length - name.replace(/[-/]+$/, '').length; name = name.slice(0, name.length - trail);
      if (!/\p{L}/u.test(name)) continue;
      const at = mm.index + mm[1].length;
      if (at > last) parent.appendChild(document.createTextNode(t.slice(last, at)));
      const chip = O.tag ? O.tag(name) : el('span', '#' + name);
      if (!O.tag) chip.className = 'tag';
      parent.appendChild(chip); last = at + 1 + name.length;
    }
    if (last < t.length) parent.appendChild(document.createTextNode(t.slice(last)));
  }

  function inline(parent, s, depth) {
    depth = depth || 0;
    if (depth === 0 && s.length > CHUNK) {
      while (s.length > CHUNK) {
        let cut = s.lastIndexOf(' ', CHUNK); if (cut < CHUNK / 2) cut = CHUNK;
        inline(parent, s.slice(0, cut), 0); s = s.slice(cut);
      }
    }
    while (s.length) {
      const m = (depth < 6 && budget-- > 0) ? INLINE.exec(s) : null;
      if (!m) { text(parent, s); return; }
      if (m.index) text(parent, s.slice(0, m.index));
      if (m[1] !== undefined) {                   // [[Note title]] or [[Note title|shown text]]
        const target = m[1].trim(), label = (m[2] || '').trim() || target;
        if (O.wikilink) parent.appendChild(O.wikilink(target, label));
        else { const w = el('span', label); w.className = 'wikilink'; parent.appendChild(w); }
      } else if (m[0][0] === '$') {               // $math$
        const src = m[0].slice(1, -1);
        parent.appendChild(root.CANViz && vizLeft-- > 0 ? root.CANViz.math(src, false) : el('code', src));
      } else if (m[4]) parent.appendChild(el('code', m[5].trim()));
      else if (m[8] !== undefined) {
        const att = ATTACH.exec(m[8].trim());
        const href = att ? null : safeHref(m[8]);
        const label = m[7] || m[8];
        if (att && m[6] === '!' && O.image) parent.appendChild(O.image(att[1], m[7] || ''));       // an image stored in this note
        else if (att && O.attachment) parent.appendChild(O.attachment(att[1], label));          // a file stored in this note
        else if (m[6] === '!') {                  // other images are never loaded; show as a link
          const a = el('a'); a.append(document.createTextNode('[image: ' + label + ']'));
          if (href) { a.href = href; a.rel = 'noopener noreferrer'; a.target = '_blank'; }
          parent.appendChild(a);
        } else if (href) {
          const a = el('a'); a.href = href; a.rel = 'noopener noreferrer'; a.target = '_blank'; a.title = href;
          inline(a, label, depth + 1); parent.appendChild(a);
        } else { parent.appendChild(document.createTextNode(m[0])); }
      } else {
        const body = m[9] ?? m[10] ?? m[11] ?? m[12] ?? m[13] ?? m[14] ?? m[15];
        const tag = (m[9] !== undefined || m[10] !== undefined) ? 'strong' : m[11] !== undefined ? 'del'
          : m[14] !== undefined ? 'u' : m[15] !== undefined ? 'mark' : 'em';
        const e = el(tag); inline(e, body, depth + 1); parent.appendChild(e);
      }
      s = s.slice(m.index + m[0].length);
    }
  }

  function trimHeading(t) {              // strip an optional closing run of #, without a regex
    t = t.trimEnd(); let j = t.length;
    while (j > 0 && t[j - 1] === '#') j--;
    if (j < t.length && (j === 0 || t[j - 1] === ' ' || t[j - 1] === '\t')) t = t.slice(0, j).trimEnd();
    return t;
  }

  /* opts (all optional): image(id, alt) and attachment(id, label) for files stored in the note,
   * tag(name) and wikilink(title, label) build the clickable nodes. */
  function render(src, qd, opts) {
    if (typeof qd === 'object' && qd) { opts = qd; qd = 0; }
    qd = qd || 0;
    if (qd === 0) { budget = 20000; vizLeft = MAX_VIZ; O = opts || {}; }
    const frag = document.createDocumentFragment();
    src = String(src);
    let cut = false;
    if (src.length > MAX_SRC) { src = src.slice(0, MAX_SRC); cut = true; }
    const lines = [];
    for (const l of src.replace(/\r\n?/g, '\n').split('\n')) {     // bound every line
      if (l.length <= MAX_LINE) lines.push(l);
      else for (let k = 0; k < l.length; k += MAX_LINE) lines.push(l.slice(k, k + MAX_LINE));
    }
    let i = 0;
    const isBlank = (l) => /^\s*$/.test(l);
    const cells = (l) => l.trim().replace(/^\|/, '').replace(/\|$/, '').split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, '|'));
    const isSep = (l) => /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(l) && l.includes('-');
    const startsBlock = (l) => /^(#{1,6}\s|```|>\s?|\s*([-*+]|\d+[.)])\s|\s*([-*_])(\s*\3){2,}\s*$)/.test(l);
    while (i < lines.length) {
      const line = lines[i];
      if (isBlank(line)) { i++; continue; }
      let m;
      if ((m = /^```+\s*([\w-]*)\s*$/.exec(line))) {
        const buf = []; i++;
        while (i < lines.length && !/^```+\s*$/.test(lines[i])) buf.push(lines[i++]);
        i++;
        const lang = m[1].toLowerCase(), V = root.CANViz;
        if (V && vizLeft > 0 && (lang === 'chart' || lang === 'flow' || lang === 'math')) {
          vizLeft--; const code = buf.join('\n').slice(0, 20000);
          frag.appendChild(lang === 'chart' ? V.chart(code) : lang === 'flow' ? V.flow(code) : V.math(code, true)); continue;
        }
        const pre = el('pre'); pre.appendChild(el('code', buf.join('\n'))); frag.appendChild(pre); continue;
      }
      if (/^\s*\$\$\s*$/.test(line) && root.CANViz && vizLeft > 0) {     // $$ block math $$
        const buf = []; i++;
        while (i < lines.length && !/^\s*\$\$\s*$/.test(lines[i]) && buf.length < 100) buf.push(lines[i++]);
        i++; vizLeft--; frag.appendChild(root.CANViz.math(buf.join(' '), true)); continue;
      }
      if ((m = /^(#{1,6})\s+(.*)$/.exec(line))) {
        const h = el('h' + m[1].length); inline(h, trimHeading(m[2])); frag.appendChild(h); i++; continue;
      }
      if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) { frag.appendChild(el('hr')); i++; continue; }
      if (line.includes('|') && i + 1 < lines.length && isSep(lines[i + 1]) && cells(line).length === cells(lines[i + 1]).length && cells(line).length <= 100) {
        const aligns = cells(lines[i + 1]).map((c) => (/^:-+:$/.test(c) ? 'c' : /^-+:$/.test(c) ? 'r' : /^:-+$/.test(c) ? 'l' : ''));
        const table = el('table'), thead = el('thead'), tbody = el('tbody');
        const row = (src, tag, parent) => { const tr = el('tr'); cells(src).forEach((c, k) => { const cell = el(tag); if (aligns[k]) cell.className = 'al-' + aligns[k]; inline(cell, c); tr.appendChild(cell); }); parent.appendChild(tr); };
        row(line, 'th', thead); i += 2;
        while (i < lines.length && !isBlank(lines[i]) && lines[i].includes('|')) row(lines[i++], 'td', tbody);
        table.appendChild(thead); table.appendChild(tbody); frag.appendChild(table); continue;
      }
      if (qd < MAX_BQ_DEPTH && /^>\s?/.test(line)) {
        const buf = [];
        while (i < lines.length && /^>\s?/.test(lines[i])) buf.push(lines[i++].replace(/^>\s?/, ''));
        const bq = el('blockquote'); bq.appendChild(render(buf.join('\n'), qd + 1)); frag.appendChild(bq); continue;
      }
      if ((m = /^(\s*)([-*+]|\d+[.)])\s+/.exec(line))) {
        const ordered = /\d/.test(m[2]);
        const list = el(ordered ? 'ol' : 'ul');
        while (i < lines.length && (m = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/.exec(lines[i])) && /\d/.test(m[2]) === ordered) {
          const li = el('li'); let t = m[3]; const task = /^\[([ xX])\]\s+(.*)$/.exec(t);
          if (task) { const cb = el('input'); cb.type = 'checkbox'; cb.disabled = true; cb.checked = task[1] !== ' '; li.appendChild(cb); t = task[2]; }
          inline(li, t); list.appendChild(li); i++;
        }
        frag.appendChild(list); continue;
      }
      const buf = [];
      while (i < lines.length && !isBlank(lines[i]) && (buf.length === 0 || !startsBlock(lines[i]))) buf.push(lines[i++]);
      const p = el('p'); inline(p, buf.join('\n')); frag.appendChild(p);
    }
    if (cut) frag.appendChild(el('p', '[preview shortened: the note is very long]'));
    return frag;
  }
  root.renderMarkdown = render;
  root.safeHref = safeHref;
})(window);
