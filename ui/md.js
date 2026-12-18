/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* Minimal, XSS-safe Markdown renderer.
 * Builds DOM nodes with createElement/textContent ONLY. There is no HTML-string injection, no raw HTML
 * pass-through, no remote images (tracking), and links are limited to http(s)/mailto.
 * Supported: headings (# and underlined), paragraphs with hard line breaks, **bold**, *italic*,
 * ***both***, ~~strike~~, ++underline++, ==highlight==, `code`, backslash escapes, links,
 * <autolinks> and bare https:// URLs, nested and numbered lists, task lists, tables with
 * alignment, block quotes and callouts (> [!NOTE]), fenced (``` or ~~~) and indented code,
 * horizontal rules and footnotes ([^1]).
 * Extras: #tags, [[wiki links]], images attached to the note (`attachment:<id>`), ```chart and
 * ```flow blocks and $math$ (drawn by viz.js), ```drawing blocks (ink.js). What a tag, link or attachment does is decided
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

  // One pass over inline syntax; the first (leftmost) match wins. Named groups say which one.
  const INLINE = new RegExp([
    String.raw`\[\[(?<wt>[^\[\]\n|]{1,200})(?:\|(?<wl>[^\[\]\n]{0,200}))?\]\]`,          // [[Note]] / [[Note|text]]
    String.raw`\[\^(?<fn>[^\]\s]{1,40})\]`,                                               // footnote reference
    String.raw`(?<br> {2,}\n|\\\n)`,                                                       // hard line break
    String.raw`\\(?<esc>[!-/:-@\[-\x60{-~])`,                                              // \* \_ \# …
    String.raw`(?<![\\$\w])\$(?=[^\s$])(?<math>[^$\n]{0,500}?[^\s$\\])?\$(?![\w$])`,       // $math$
    String.raw`(?<ticks>\x60+)(?<code>[\s\S]*?[^\x60])\k<ticks>(?!\x60)`,                  // \`code\`
    String.raw`(?<bang>!?)\[(?<label>[^\]]*)\]\((?<url>[^)\s]*)(?:\s+"[^"]*")?\)`,         // [text](url) / ![alt](src)
    String.raw`<(?<auto>(?:https?:\/\/|mailto:)[^\s<>]{1,2000})>`,                          // <https://…>
    String.raw`(?<![\w\/<(\["'=@.-])(?<bare>https?:\/\/[^\s<>()\[\]]{0,2000}[^\s<>()\[\].,;:!?'"*_~])`, // https://…
    String.raw`\*\*\*(?=\S)(?<bi>[\s\S]+?)(?<=\S)\*\*\*`,                                  // ***bold italic***
    String.raw`\*\*(?<b>[\s\S]+?)\*\*`,
    String.raw`(?<![A-Za-z0-9_])__(?=\S)(?<b2>[\s\S]+?)(?<=\S)__(?![A-Za-z0-9_])`,
    String.raw`~~(?<del>[\s\S]+?)~~`,
    String.raw`\*(?<em>[^*\s][^*]*?)\*`,
    String.raw`(?<![A-Za-z0-9_])_(?=[^\s_])(?<em2>[^_]*?)(?<=[^\s_])_(?![A-Za-z0-9_])`,
    String.raw`\+\+(?=\S)(?<u>[\s\S]+?)(?<=\S)\+\+`,
    String.raw`==(?=\S)(?<mark>[\s\S]+?)(?<=\S)==`,
  ].join('|'));

  // Work limits: the inline regex is super-linear on adversarial input (e.g. a long run of
  // backticks), so text is processed in bounded pieces and a render has an overall budget.
  const CHUNK = 2000, MAX_SRC = 500000, MAX_BQ_DEPTH = 8, MAX_LINE = 4000, MAX_VIZ = 40, MAX_LIST_DEPTH = 8, MAX_FN = 200;
  let budget = 0, vizLeft = 0, O = {}, inLink = 0, notes = null;
  const ATTACH = /^attachment:([0-9a-f]{32})$/;
  const CALLOUT = /^\[!(note|info|tip|success|important|question|warning|caution|danger|bug|example|quote)\][+-]?(?:\s+(.*))?$/i;
  const CALLOUT_KIND = { info: 'note', success: 'tip', question: 'tip', danger: 'caution', bug: 'caution', example: 'note', quote: 'note' };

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

  function link(parent, href, label, depth) {
    if (inLink) { parent.appendChild(document.createTextNode(label)); return; }   // never a link inside a link
    const a = el('a'); a.href = href; a.rel = 'noopener noreferrer'; a.target = '_blank'; a.title = href;
    inLink++; try { inline(a, label, depth + 1); } finally { inLink--; }
    parent.appendChild(a);
  }

  /* A footnote reference: a small number that scrolls to the note's text. Never a #fragment
   * link: the page address carries the session, so the hash is left alone. */
  function footRef(parent, id) {
    if (!notes || !notes.defs.has(id)) { parent.appendChild(document.createTextNode('[^' + id + ']')); return; }
    let n = notes.order.indexOf(id);
    if (n < 0) { if (notes.order.length >= MAX_FN) { parent.appendChild(document.createTextNode('[^' + id + ']')); return; } notes.order.push(id); n = notes.order.length - 1; }
    const sup = el('sup'); sup.className = 'fnref';
    const a = el('a', String(n + 1)); a.href = '#'; a.setAttribute('aria-label', 'Footnote ' + (n + 1));
    a.addEventListener('click', (e) => {
      e.preventDefault();
      const box = a.closest('.md') || document;
      const t = box.querySelector('.footnotes li[data-fn="' + (n + 1) + '"]'); if (t) t.scrollIntoView({ block: 'nearest' });
    });
    sup.appendChild(a); parent.appendChild(sup);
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
      const g = m.groups;
      if (g.wt !== undefined) {                   // [[Note title]] or [[Note title|shown text]]
        const target = g.wt.trim(), label = (g.wl || '').trim() || target;
        if (O.wikilink && !inLink) parent.appendChild(O.wikilink(target, label));
        else { const w = el('span', label); w.className = 'wikilink'; parent.appendChild(w); }
      } else if (g.fn !== undefined) footRef(parent, g.fn);
      else if (g.br !== undefined) parent.appendChild(el('br'));
      else if (g.esc !== undefined) parent.appendChild(document.createTextNode(g.esc));
      else if (m[0][0] === '$') {                 // $math$
        const src = m[0].slice(1, -1);
        parent.appendChild(root.CANViz && vizLeft-- > 0 ? root.CANViz.math(src, false) : el('code', src));
      } else if (g.ticks !== undefined) parent.appendChild(el('code', g.code.trim()));
      else if (g.url !== undefined) {
        const att = ATTACH.exec(g.url.trim());
        const href = att ? null : safeHref(g.url);
        const label = g.label || g.url;
        if (att && g.bang === '!' && O.image) parent.appendChild(O.image(att[1], g.label || ''));       // an image stored in this note
        else if (att && O.attachment) parent.appendChild(O.attachment(att[1], label));                // a file stored in this note
        else if (g.bang === '!') {                // other images are never loaded; show as a link
          const a = el('a'); a.append(document.createTextNode('[image: ' + label + ']'));
          if (href && !inLink) { a.href = href; a.rel = 'noopener noreferrer'; a.target = '_blank'; }
          parent.appendChild(a);
        } else if (href) link(parent, href, label, depth);
        else parent.appendChild(document.createTextNode(m[0]));
      } else if (g.auto !== undefined || g.bare !== undefined) {
        const u = g.auto ?? g.bare, href = safeHref(u);
        if (href && !inLink) { const a = el('a', u.replace(/^mailto:/, '')); a.href = href; a.rel = 'noopener noreferrer'; a.target = '_blank'; a.title = href; parent.appendChild(a); }
        else parent.appendChild(document.createTextNode(m[0]));
      } else if (g.bi !== undefined) {
        const st = el('strong'), em = el('em'); inline(em, g.bi, depth + 1); st.appendChild(em); parent.appendChild(st);
      } else {
        const body = g.b ?? g.b2 ?? g.del ?? g.em ?? g.em2 ?? g.u ?? g.mark;
        const tag = (g.b !== undefined || g.b2 !== undefined) ? 'strong' : g.del !== undefined ? 'del'
          : g.u !== undefined ? 'u' : g.mark !== undefined ? 'mark' : 'em';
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

  const LIST = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
  const indentOf = (l) => /^\s*/.exec(l)[0].length;
  const isBlank = (l) => /^\s*$/.test(l);
  const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([\w+#.-]*)[^`]*$/;
  const startsBlock = (l) => /^ {0,3}(#{1,6}\s|```|~~~|>|\$\$|([-*+]|\d{1,9}[.)])\s|([-*_])(\s*\3){2,}\s*$)/.test(l);

  /* A list and its sub-lists. Items at a deeper indent become a nested list (up to
   * MAX_LIST_DEPTH); lines that continue an item are joined to it. */
  function list(lines, i, depth) {
    const first = LIST.exec(lines[i]), base = first[1].length, ordered = /\d/.test(first[2]);
    const box = el(ordered ? 'ol' : 'ul');
    if (ordered) { const n = parseInt(first[2], 10); if (n !== 1) box.start = n; }
    let li = null, buf = [];
    const flush = () => { if (li && buf.length) { inline(li, buf.join('\n')); buf = []; } };
    while (i < lines.length) {
      const line = lines[i];
      if (isBlank(line)) {                         // a blank line ends the list unless more of it follows
        let j = i + 1; while (j < lines.length && isBlank(lines[j])) j++;
        if (j < lines.length && li && (indentOf(lines[j]) > base || (LIST.test(lines[j]) && indentOf(lines[j]) === base))) { i = j; continue; }
        break;
      }
      const m = LIST.exec(line);
      if (m) {
        const ind = m[1].length;
        if (ind < base) break;
        if (ind > base + 1 && li && depth < MAX_LIST_DEPTH) { flush(); const r = list(lines, i, depth + 1); li.appendChild(r.box); i = r.i; continue; }
        if (/\d/.test(m[2]) !== ordered) break;
        flush();
        li = el('li'); box.appendChild(li);
        let t = m[3]; const task = /^\[([ xX])\]\s+(.*)$/.exec(t);
        if (task) { const cb = el('input'); cb.type = 'checkbox'; cb.disabled = true; cb.checked = task[1] !== ' '; li.appendChild(cb); li.className = 'task'; t = task[2]; }
        buf.push(t); i++; continue;
      }
      if (indentOf(line) > base || !startsBlock(line)) { buf.push(line.trim()); i++; continue; }   // continuation line
      break;
    }
    flush();
    return { box, i };
  }

  function callout(kind, title, bodyLines, qd) {
    const k = kind.toLowerCase(), cls = CALLOUT_KIND[k] || k;
    const box = el('div'); box.className = 'callout callout-' + cls; box.setAttribute('role', 'note');
    const head = el('p'); head.className = 'callout-title';
    if (title) inline(head, title); else head.textContent = k[0].toUpperCase() + k.slice(1);
    box.appendChild(head);
    if (bodyLines.length) box.appendChild(render(bodyLines.join('\n'), qd + 1));
    return box;
  }

  /* opts (all optional): image(id, alt) and attachment(id, label) for files stored in the note,
   * tag(name) and wikilink(title, label) build the clickable nodes; drawing(code) shows a
   * ```drawing block (ink.js's view() without it). */
  function render(src, qd, opts) {
    if (typeof qd === 'object' && qd) { opts = qd; qd = 0; }
    qd = qd || 0;
    const top = qd === 0;
    if (top) { budget = 20000; vizLeft = MAX_VIZ; O = opts || {}; inLink = 0; notes = { defs: new Map(), order: [] }; }
    const frag = document.createDocumentFragment();
    src = String(src);
    let cut = false;
    if (src.length > MAX_SRC) { src = src.slice(0, MAX_SRC); cut = true; }
    let lines = [];
    for (const l of src.replace(/\r\n?/g, '\n').split('\n')) {     // bound every line; tabs at the start count as 4 spaces
      const x = l.replace(/^\t+/, (t) => '    '.repeat(t.length));
      if (x.length <= MAX_LINE) lines.push(x);
      else for (let k = 0; k < x.length; k += MAX_LINE) lines.push(x.slice(k, k + MAX_LINE));
    }
    if (top) {                                     // footnote texts: "[^id]: text" lines, shown at the end
      lines = lines.filter((l) => {
        const f = /^\[\^([^\]\s]{1,40})\]:\s+(.*)$/.exec(l);
        if (!f || notes.defs.size >= MAX_FN) return true;
        if (!notes.defs.has(f[1])) notes.defs.set(f[1], f[2]);
        return false;
      });
    }
    let i = 0;
    const cells = (l) => l.trim().replace(/^\|/, '').replace(/\|$/, '').split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, '|'));
    const isSep = (l) => /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(l) && l.includes('-');
    let afterBlank = true;
    while (i < lines.length) {
      const line = lines[i];
      if (isBlank(line)) { i++; afterBlank = true; continue; }
      const wasBlank = afterBlank; afterBlank = false;
      let m;
      if ((m = FENCE.exec(line))) {
        const fence = m[1], buf = []; i++;
        const close = new RegExp('^ {0,3}' + (fence[0] === '`' ? '`' : '~') + '{' + fence.length + ',}\\s*$');
        while (i < lines.length && !close.test(lines[i])) buf.push(lines[i++]);
        i++;
        const lang = m[2].toLowerCase(), V = root.CANViz;
        if (lang === 'drawing' && root.CANInk && vizLeft > 0) {         // a drawing (ink.js): its strokes, as drawn
          vizLeft--; const code = buf.join('\n');
          frag.appendChild(O.drawing ? O.drawing(code) : root.CANInk.view(code)); continue;
        }
        if (V && vizLeft > 0 && (lang === 'chart' || lang === 'flow' || lang === 'math')) {
          vizLeft--; const code = buf.join('\n').slice(0, 20000);
          frag.appendChild(lang === 'chart' ? V.chart(code) : lang === 'flow' ? V.flow(code) : V.math(code, true)); continue;
        }
        const pre = el('pre'), code = el('code', buf.join('\n'));
        if (lang) { pre.setAttribute('data-lang', lang.slice(0, 20)); }
        pre.appendChild(code); frag.appendChild(pre); continue;
      }
      if ((m = /^\s*\$\$(.+?)\$\$\s*$/.exec(line)) && root.CANViz && vizLeft > 0) {   // $$ one-line block math $$
        i++; vizLeft--; frag.appendChild(root.CANViz.math(m[1], true)); continue;
      }
      if (/^\s*\$\$\s*$/.test(line) && root.CANViz && vizLeft > 0) {     // $$ block math $$
        const buf = []; i++;
        while (i < lines.length && !/^\s*\$\$\s*$/.test(lines[i]) && buf.length < 100) buf.push(lines[i++]);
        i++; vizLeft--; frag.appendChild(root.CANViz.math(buf.join(' '), true)); continue;
      }
      if ((m = /^ {0,3}(#{1,6})\s+(.*)$/.exec(line)) || (m = /^ {0,3}(#{1,6})$/.exec(line))) {
        const h = el('h' + m[1].length); inline(h, trimHeading(m[2] || '')); frag.appendChild(h); i++; continue;
      }
      if (/^ {0,3}([-*_])(\s*\1){2,}\s*$/.test(line)) { frag.appendChild(el('hr')); i++; continue; }
      if (wasBlank && /^( {4})/.test(line) && !LIST.test(line)) {        // indented code block
        const buf = [];
        while (i < lines.length && (/^ {4}/.test(lines[i]) || (isBlank(lines[i]) && i + 1 < lines.length && /^ {4}/.test(lines[i + 1])))) buf.push(lines[i++].slice(4));
        const pre = el('pre'); pre.appendChild(el('code', buf.join('\n'))); frag.appendChild(pre); continue;
      }
      if (line.includes('|') && i + 1 < lines.length && isSep(lines[i + 1]) && cells(line).length === cells(lines[i + 1]).length && cells(line).length <= 100) {
        const aligns = cells(lines[i + 1]).map((c) => (/^:-+:$/.test(c) ? 'c' : /^-+:$/.test(c) ? 'r' : /^:-+$/.test(c) ? 'l' : ''));
        const table = el('table'), thead = el('thead'), tbody = el('tbody');
        const row = (src, tag, parent) => { const tr = el('tr'); cells(src).forEach((c, k) => { const cell = el(tag); if (aligns[k]) cell.className = 'al-' + aligns[k]; inline(cell, c); tr.appendChild(cell); }); parent.appendChild(tr); };
        row(line, 'th', thead); i += 2;
        while (i < lines.length && !isBlank(lines[i]) && lines[i].includes('|')) row(lines[i++], 'td', tbody);
        table.appendChild(thead); table.appendChild(tbody); frag.appendChild(table); continue;
      }
      if (qd < MAX_BQ_DEPTH && /^ {0,3}>\s?/.test(line)) {
        const buf = [];
        while (i < lines.length && /^ {0,3}>\s?/.test(lines[i])) buf.push(lines[i++].replace(/^ {0,3}>\s?/, ''));
        const c = CALLOUT.exec(buf[0].trim());
        if (c) { frag.appendChild(callout(c[1], c[2], buf.slice(1), qd)); continue; }
        const bq = el('blockquote'); bq.appendChild(render(buf.join('\n'), qd + 1)); frag.appendChild(bq); continue;
      }
      if (LIST.test(line)) { const r = list(lines, i, 0); frag.appendChild(r.box); i = r.i; continue; }
      const buf = [];
      let setext = 0;
      while (i < lines.length && !isBlank(lines[i]) && (buf.length === 0 || !startsBlock(lines[i]) || /^ {0,3}-+\s*$/.test(lines[i]))) {
        if (buf.length && /^ {0,3}=+\s*$/.test(lines[i])) { setext = 1; i++; break; }
        if (buf.length && /^ {0,3}-+\s*$/.test(lines[i])) { setext = 2; i++; break; }
        buf.push(lines[i++]);
      }
      const p = el(setext ? 'h' + setext : 'p'); inline(p, setext ? buf.join(' ').trim() : buf.join('\n')); frag.appendChild(p);
    }
    if (cut) frag.appendChild(el('p', '[preview shortened: the note is very long]'));
    if (top && notes.order.length) {               // footnotes, in the order they are first referenced
      const sec = el('section'); sec.className = 'footnotes'; sec.setAttribute('aria-label', 'Footnotes');
      const ol = el('ol');
      notes.order.forEach((id, k) => { const li = el('li'); li.setAttribute('data-fn', String(k + 1)); inline(li, notes.defs.get(id)); ol.appendChild(li); });
      sec.appendChild(el('hr')); sec.appendChild(ol); frag.appendChild(sec);
    }
    return frag;
  }
  root.renderMarkdown = render;
  root.safeHref = safeHref;
})(window);
