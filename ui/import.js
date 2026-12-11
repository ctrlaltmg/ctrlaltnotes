/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* Reading exports of other notes apps, in the page, before anything reaches the vault.
 *
 *  - .zip archives (Notion, Bear backups, Google Takeout, Standard Notes, Simplenote, Joplin
 *    and Obsidian folders zipped …), read with the browser's own DecompressionStream.
 *  - Evernote .enex, HTML exports (Notion, Zoho Notebook, Google Keep, Evernote HTML …) and
 *    Day One JSON are turned into Markdown here.
 *  - Everything else (Markdown, text, the JSON formats) goes to the vault as text; the Rust
 *    parsers in crates/core/src/import.rs read it.
 *
 * Safety: files are only read, never opened or run. XML and HTML go through DOMParser, which
 * builds an inert document (no scripts, no network, no external entities); nodes are only
 * read, never inserted into the page. Every size and count is bounded, a zip bomb stops at
 * the limits, and paths are only labels (the vault never writes to them). */
(function (root) {
  'use strict';
  const LIMIT = { entries: 50000, entry: 64 * 1024 * 1024, total: 1024 * 1024 * 1024, cd: 64 * 1024 * 1024, depth: 1, xml: 300 * 1024 * 1024, md: 4 * 1024 * 1024 };
  const TEXT_EXT = /\.(md|markdown|mdown|txt|text|json)$/i;
  const base = (p) => p.split('/').pop();
  const stemOf = (p) => base(p).replace(/\.[^.]+$/, '');
  const dirOf = (p) => { const i = p.lastIndexOf('/'); return i < 0 ? '' : p.slice(0, i + 1); };
  const hidden = (p) => p.split('/').some((s) => s.startsWith('.') || s === '__MACOSX');
  const safeTitle = (t) => String(t || '').replace(/[\u0000-\u001f\u007f/\\]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 180) || 'Untitled';

  /* An entry: a picked file, a file inside a zip, or one made here (an Evernote resource). */
  function fileEntry(f) { return { path: (f.webkitRelativePath || f.name).replace(/\\/g, '/'), size: f.size, blob: f }; }
  const textOf = (e) => (e.text != null ? Promise.resolve(e.text) : e.blob.text());
  const bytesOf = async (e) => (e.bytes ? e.bytes : new Uint8Array(await e.blob.arrayBuffer()));

  /* ---------------- zip ---------------- */
  const u16 = (b, o) => b[o] | (b[o + 1] << 8), u32 = (b, o) => (b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)) >>> 0;
  const slice = async (blob, a, b) => new Uint8Array(await blob.slice(a, b).arrayBuffer());
  async function isZip(blob) { if (blob.size < 22) return false; const h = await slice(blob, 0, 4); return h[0] === 0x50 && h[1] === 0x4b && h[2] === 3 && h[3] === 4; }
  async function inflate(data, max) {
    if (typeof DecompressionStream === 'undefined') throw new Error('this window cannot read zip files; unzip it and choose the folder');
    const ds = new DecompressionStream('deflate-raw'), w = ds.writable.getWriter();
    w.write(data).catch(() => {}); w.close().catch(() => {});
    const r = ds.readable.getReader(), parts = []; let n = 0;
    for (;;) {
      const { done, value } = await r.read(); if (done) break;
      n += value.length; if (n > max) { r.cancel().catch(() => {}); throw new Error('a file in the zip is larger than it claims'); }
      parts.push(value);
    }
    const out = new Uint8Array(n); let o = 0; for (const p of parts) { out.set(p, o); o += p.length; }
    return out;
  }
  /* List a zip's files (central directory). Data is read lazily, one entry at a time. */
  async function readZip(blob, prefix, budget) {
    const tailLen = Math.min(blob.size, 65557), tail = await slice(blob, blob.size - tailLen, blob.size);
    let eocd = -1; for (let i = tail.length - 22; i >= 0; i--) if (u32(tail, i) === 0x06054b50) { eocd = i; break; }
    if (eocd < 0) throw new Error('not a readable zip file');
    const count = u16(tail, eocd + 10), cdSize = u32(tail, eocd + 12), cdOff = u32(tail, eocd + 16);
    if (count === 0xffff || cdSize === 0xffffffff || cdOff === 0xffffffff) throw new Error('very large (ZIP64) archives are not supported; unzip it and choose the folder');
    if (count > LIMIT.entries || cdSize > LIMIT.cd || cdOff + cdSize > blob.size) throw new Error('this zip has too many files');
    const cd = await slice(blob, cdOff, cdOff + cdSize), out = [], dec = new TextDecoder('utf-8');
    let p = 0;
    for (let k = 0; k < count && p + 46 <= cd.length; k++) {
      if (u32(cd, p) !== 0x02014b50) break;
      const flags = u16(cd, p + 8), method = u16(cd, p + 10), csize = u32(cd, p + 20), usize = u32(cd, p + 24);
      const nl = u16(cd, p + 28), xl = u16(cd, p + 30), cl = u16(cd, p + 32), loff = u32(cd, p + 42);
      const name = dec.decode(cd.subarray(p + 46, p + 46 + nl)).replace(/\\/g, '/');
      p += 46 + nl + xl + cl;
      if (name.endsWith('/') || hidden(name) || flags & 1 || (method !== 0 && method !== 8)) continue;   // folders, hidden, encrypted, unknown
      if (usize > LIMIT.entry || csize === 0xffffffff || loff === 0xffffffff) continue;
      const entry = { path: prefix + name, size: usize, method, csize, loff, zip: blob };
      entry.read = async () => {
        if ((budget.used += usize) > LIMIT.total) throw new Error('the archive unpacks to more than 1 GB');
        const lh = await slice(blob, loff, loff + 30);
        if (u32(lh, 0) !== 0x04034b50) throw new Error('damaged zip file');
        const start = loff + 30 + u16(lh, 26) + u16(lh, 28), data = await slice(blob, start, start + csize);
        const bytes = method === 0 ? data : await inflate(data, Math.min(usize, LIMIT.entry));
        if (bytes.length !== usize) throw new Error('damaged zip file');
        return bytes;
      };
      out.push(entry);
    }
    return out;
  }

  /* All entries of the picked files, with zips unpacked (and zips inside zips, one level). */
  async function expand(files, note) {
    const out = [], budget = { used: 0 };
    const add = async (e, depth) => {
      const zipName = /\.(zip|bear2bk)$/i.test(e.path);
      if (zipName && depth <= LIMIT.depth) {
        const blob = e.blob || new Blob([await e.read()]);
        if (!(await isZip(blob))) throw new Error('not a readable zip file');
        {
          const list = await readZip(blob, dirOf(e.path) + (depth ? stemOf(e.path) + '/' : ''), budget);
          for (const x of list) {
            const lazy = { path: x.path, size: x.size, read: x.read, origin: e.origin };
            if (/\.(zip|bear2bk)$/i.test(x.path)) await add(lazy, depth + 1); else out.push(lazy);
          }
          return;
        }
      }
      out.push(e);
    };
    for (const f of files) {
      const e = fileEntry(f); e.origin = e.path;     // which picked file an entry came from
      if (hidden(e.path)) continue;
      try { await add(e, 0); } catch (err) { note(base(e.path) + ': ' + err.message); }
    }
    // lazy zip entries: give them the same text()/bytes() shape as picked files
    for (const e of out) if (e.read && !e.blob) { const r = e.read; e.blob = { text: async () => new TextDecoder('utf-8').decode(await r()), arrayBuffer: async () => (await r()).buffer }; }
    return out;
  }

  /* ---------------- HTML -> Markdown (DOM walk over an inert document) ---------------- */
  const SKIP = new Set(['SCRIPT', 'STYLE', 'HEAD', 'NOSCRIPT', 'IFRAME', 'OBJECT', 'EMBED', 'SVG', 'TEMPLATE', 'CANVAS', 'VIDEO', 'AUDIO', 'FORM', 'BUTTON', 'SELECT', 'TEXTAREA', 'TITLE', 'META', 'LINK']);
  function htmlToMd(rootEl, hooks) {
    let out = '', budget = 200000;
    const inl = (n, depth) => {
      if (--budget < 0 || depth > 64) return '';
      if (n.nodeType === 3) return n.nodeValue.replace(/\s+/g, ' ');
      if (n.nodeType !== 1 || SKIP.has(n.tagName)) return '';
      const t = n.tagName, kids = () => [...n.childNodes].map((c) => inl(c, depth + 1)).join('');
      const wrap = (m) => { const k = kids(); return k.trim() ? m + k.trim() + m : k; };
      switch (t) {
        case 'BR': return '\n';
        case 'B': case 'STRONG': return wrap('**');
        case 'I': case 'EM': return wrap('*');
        case 'U': case 'INS': return wrap('++');
        case 'S': case 'STRIKE': case 'DEL': return wrap('~~');
        case 'MARK': return wrap('==');
        case 'CODE': case 'KBD': case 'TT': return '`' + n.textContent.replace(/`/g, "'") + '`';
        case 'A': {
          const href = n.getAttribute('href') || '', k = kids().trim();
          if (/^(https?:|mailto:)/i.test(href)) return '[' + (k || href) + '](' + href.replace(/[()\s]/g, encodeURIComponent) + ')';
          if (href && !href.startsWith('#') && !/^[a-z][a-z0-9+.-]*:/i.test(href)) return '[' + (k || base(href)) + '](' + href.replace(/[()\s]/g, encodeURIComponent) + ')';   // a file of the export
          return k;
        }
        case 'IMG': {
          const src = n.getAttribute('src') || '', alt = (n.getAttribute('alt') || '').replace(/[[\]]/g, '');
          const ref = hooks.image(src);
          return ref ? '![' + alt + '](' + ref + ')' : '';
        }
        // the HTML parser does not know these are self-closing: text after them becomes their
        // children, so it is kept here
        case 'EN-MEDIA': { const ref = hooks.media(n); return (ref ? (ref.image ? '![](' + ref.path + ')' : '[' + ref.name + '](' + ref.path + ')') : '') + kids(); }
        case 'EN-TODO': return (n.getAttribute('checked') === 'true' ? '- [x] ' : '- [ ] ') + kids();
        case 'INPUT': return n.getAttribute('type') === 'checkbox' ? (n.hasAttribute('checked') ? '[x] ' : '[ ] ') : '';
        default: return isBlock(t) ? '\n' + block(n, depth + 1) + '\n' : kids();
      }
    };
    const isBlock = (t) => /^(P|DIV|H[1-6]|UL|OL|LI|BLOCKQUOTE|PRE|TABLE|HR|SECTION|ARTICLE|HEADER|FOOTER|MAIN|FIGURE|FIGCAPTION|DETAILS|SUMMARY|DL|DT|DD|EN-NOTE|BODY|ASIDE|NAV)$/.test(t);
    const line = (s) => s.replace(/[ \t]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
    function list(n, ordered, depth, indent) {
      let k = 0, s = '';
      for (const li of n.children) {
        if (li.tagName !== 'LI') continue; k++;
        let body = '', sub = '';
        for (const c of li.childNodes) {
          if (c.nodeType === 1 && (c.tagName === 'UL' || c.tagName === 'OL')) sub += list(c, c.tagName === 'OL', depth + 1, indent + '  ');
          else body += c.nodeType === 1 && isBlock(c.tagName) ? ' ' + line(block(c, depth + 1)).replace(/\n+/g, ' ') : inl(c, depth + 1);
        }
        const checked = li.classList && (li.classList.contains('checked') || li.getAttribute('data-checked') === 'true');
        const todo = li.closest && li.closest('ul.to-do-list, ul[data-type=taskList]') ? (checked ? '[x] ' : '[ ] ') : '';
        s += indent + (ordered ? k + '. ' : '- ') + todo + body.replace(/\s+/g, ' ').trim() + '\n' + sub;
      }
      return s;
    }
    function table(n, depth) {
      // A cell's `|` becomes `\|`. md.js splits cells on a `|` that has no `\` before it and then
      // turns `\|` back into `|`, so a `\` in the text needs no escape of its own.
      const rows = [...n.querySelectorAll('tr')].slice(0, 2000).map((tr) => [...tr.children].slice(0, 50).map((c) => inl(c, depth + 1).replace(/\s+/g, ' ').trim().split('|').join('\\|')));
      if (!rows.length) return '';
      const w = Math.max(...rows.map((r) => r.length)), pad = (r) => r.concat(Array(w - r.length).fill(''));
      return ['| ' + pad(rows[0]).join(' | ') + ' |', '|' + ' --- |'.repeat(w), ...rows.slice(1).map((r) => '| ' + pad(r).join(' | ') + ' |')].join('\n');
    }
    function block(n, depth) {
      if (--budget < 0 || depth > 64) return '';
      const t = n.tagName;
      // the heading's children, not the heading itself: inl() of a block element calls block() again
      if (/^H[1-6]$/.test(t)) return '#'.repeat(+t[1]) + ' ' + [...n.childNodes].map((c) => inl(c, depth + 1)).join('').replace(/\s+/g, ' ').trim();
      if (t === 'UL' || t === 'OL') return list(n, t === 'OL', depth, '');
      if (t === 'PRE') return '```\n' + n.textContent.replace(/```/g, "'''").replace(/\n$/, '') + '\n```';
      if (t === 'BLOCKQUOTE') return line(children(n, depth)).split('\n').map((l) => '> ' + l).join('\n');
      if (t === 'TABLE') return table(n, depth);
      if (t === 'HR') return '---';
      return children(n, depth);
    }
    function children(n, depth) {
      let s = '';
      for (const c of n.childNodes) s += c.nodeType === 1 && isBlock(c.tagName) ? '\n\n' + block(c, depth + 1) + '\n\n' : inl(c, depth + 1);
      return s;
    }
    out = line(block(rootEl, 0));
    return out.length > LIMIT.md ? out.slice(0, LIMIT.md) : out;
  }

  /* data: images inside HTML become files of the import */
  function dataUriFile(src, made, folder) {
    const m = /^data:(image\/(png|jpeg|gif|webp));base64,([A-Za-z0-9+/=\s]+)$/.exec(src);
    if (!m || m[3].length > 6 * 1024 * 1024) return null;
    try {
      const bin = atob(m[3].replace(/\s/g, '')), b = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) b[i] = bin.charCodeAt(i);
      const name = 'image-' + (made.length + 1) + '.' + (m[2] === 'jpeg' ? 'jpg' : m[2]);
      made.push({ path: folder + '_inline/' + name, size: b.length, bytes: b });
      return '_inline/' + name;
    } catch (_) { return null; }
  }

  function convertHtml(text, path, made) {
    const doc = new DOMParser().parseFromString(text, 'text/html');
    const h1 = doc.querySelector('h1.page-title, header h1, h1');
    const title = safeTitle((doc.title || (h1 && h1.textContent) || stemOf(path)).trim());
    if (h1 && h1.textContent.trim() === title) h1.remove();
    const folder = dirOf(path);
    const md = htmlToMd(doc.body || doc.documentElement, {
      image: (src) => (src.startsWith('data:') ? dataUriFile(src, made, folder) : /^[a-z][a-z0-9+.-]*:/i.test(src) || src.startsWith('/') ? null : src),
      media: () => null,
    });
    return { path: folder + title + '.md', text: md };
  }

  /* ---------------- Evernote .enex ---------------- */
  function md5hex(bytes) {      /* only to match Evernote's resource ids (<en-media hash>), not for security */
    const K = [], S = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    for (let i = 0; i < 64; i++) K[i] = Math.floor(Math.abs(Math.sin(i + 1)) * 4294967296) >>> 0;
    const n = bytes.length, words = new Uint32Array((((n + 8) >>> 6) + 1) * 16);
    for (let i = 0; i < n; i++) words[i >> 2] |= bytes[i] << ((i % 4) * 8);
    words[n >> 2] |= 0x80 << ((n % 4) * 8); words[words.length - 2] = (n * 8) >>> 0; words[words.length - 1] = Math.floor(n / 536870912);
    let [a0, b0, c0, d0] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    for (let o = 0; o < words.length; o += 16) {
      let [a, b, c, d] = [a0, b0, c0, d0];
      for (let i = 0; i < 64; i++) {
        let f, g; const r = i >> 4;
        if (r === 0) { f = (b & c) | (~b & d); g = i; } else if (r === 1) { f = (d & b) | (~d & c); g = (5 * i + 1) % 16; }
        else if (r === 2) { f = b ^ c ^ d; g = (3 * i + 5) % 16; } else { f = c ^ (b | ~d); g = (7 * i) % 16; }
        const tmp = d; d = c; c = b;
        const x = (a + f + K[i] + words[o + g]) >>> 0, s = S[r * 4 + (i % 4)];
        b = (b + ((x << s) | (x >>> (32 - s)))) >>> 0; a = tmp;
      }
      a0 = (a0 + a) >>> 0; b0 = (b0 + b) >>> 0; c0 = (c0 + c) >>> 0; d0 = (d0 + d) >>> 0;
    }
    return [a0, b0, c0, d0].map((v) => [0, 8, 16, 24].map((s) => ((v >>> s) & 255).toString(16).padStart(2, '0')).join('')).join('');
  }
  const EXT = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/webp': 'webp', 'application/pdf': 'pdf' };
  function convertEnex(text, path, made, note) {
    const doc = new DOMParser().parseFromString(text, 'application/xml');
    if (doc.getElementsByTagName('parsererror').length) { note(base(path) + ': not a readable Evernote file'); return []; }
    const book = safeTitle(stemOf(path)), folder = dirOf(path) + book + '/', notes = [];
    const get = (el, tag) => { const x = el.getElementsByTagName(tag)[0]; return x ? x.textContent : ''; };
    let r = 0;
    for (const n of [...doc.getElementsByTagName('note')].slice(0, 50000)) {
      const title = safeTitle(get(n, 'title'));
      const res = new Map(), extra = [];
      for (const rs of n.getElementsByTagName('resource')) {
        const b64 = get(rs, 'data').replace(/\s+/g, ''); if (!b64 || b64.length > 6 * 1024 * 1024) continue;
        let bytes; try { const bin = atob(b64); bytes = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i); } catch (_) { continue; }
        const mime = get(rs, 'mime'), fname = safeTitle(get(rs, 'file-name') || ('file.' + (EXT[mime] || 'bin'))).replace(/[()[\]]/g, '');
        const p = '_resources/' + (++r) + '-' + fname;
        made.push({ path: folder + p, size: bytes.length, bytes });
        const item = { path: encodeURI(p), name: fname, image: mime.startsWith('image/'), used: false };
        res.set(md5hex(bytes), item); extra.push(item);
      }
      const enml = new DOMParser().parseFromString(get(n, 'content'), 'text/html');
      let md = htmlToMd(enml.body, {
        image: (src) => (src.startsWith('data:') ? dataUriFile(src, made, folder) : null),
        media: (el) => { const it = res.get((el.getAttribute('hash') || '').toLowerCase()); if (it) it.used = true; return it || null; },
      });
      for (const it of extra) if (!it.used) md += '\n\n' + (it.image ? '![](' + it.path + ')' : '[' + it.name + '](' + it.path + ')');
      const tags = [...n.getElementsByTagName('tag')].map((t) => '#' + t.textContent.trim().replace(/\s+/g, '-')).filter((t) => t.length > 1);
      if (tags.length) md += '\n\n' + tags.join(' ');
      notes.push({ path: folder + title + '.md', text: md });
    }
    return notes;
  }

  /* ---------------- Day One (JSON export) ---------------- */
  function convertDayOne(json, path) {
    const folder = dirOf(path), book = safeTitle(stemOf(path)), notes = [];
    for (const e of (json.entries || []).slice(0, 50000)) {
      let text = String(e.text || '').replace(/\\([.!#*_()[\]-])/g, '$1');
      const photos = new Map((e.photos || []).concat(e.pdfAttachments || []).map((p) => [p.identifier, p]));
      text = text.replace(/dayone-moment:\/(?:\/[a-z]+)?\/([A-Za-z0-9]+)/g, (m, id) => {
        const p = photos.get(id); const h = p && p.md5;
        return p && /^[0-9a-f]+$/i.test(h || '') ? '../' + (p.type === 'pdf' ? 'pdfs/' : 'photos/') + h + '.' + String(p.type || 'jpeg').replace(/[^a-z0-9]/gi, '') : m;
      });
      const day = String(e.creationDate || '').slice(0, 10), first = text.split('\n').find((l) => l.trim()) || '';
      const title = safeTitle((day ? day + ' ' : '') + first.replace(/^#+\s*/, '').slice(0, 80));
      const tags = (e.tags || []).map((t) => '#' + String(t).trim().replace(/\s+/g, '-')).filter((t) => t.length > 1);
      notes.push({ path: folder + book + '/' + title + '.md', text: text + (tags.length ? '\n\n' + tags.join(' ') : '') });
    }
    return notes;
  }

  /* ---------------- the whole import ---------------- */
  const b64url = (bytes) => { let s = ''; for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000)); return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, ''); };

  async function run(files, call, opts) {
    const problems = [], note = (m) => { if (problems.length < 20) problems.push(m); };
    const status = opts.status || (() => {});
    status('Reading the files…');
    const entries = await expand(files, note), made = [];
    const stems = new Set(entries.filter((e) => /\.json$/i.test(e.path)).map((e) => dirOf(e.path) + stemOf(e.path)));
    const simplenoteZips = new Set();
    let skipped = 0;
    /** @type {{ path: string, text: string, origin?: string, entry?: object }[]} */
    const texts = [];
    for (const e of entries) {
      const p = e.path, lower = p.toLowerCase();
      try {
        if (/\.enex$/i.test(p)) { if (e.size > LIMIT.xml) { skipped++; note(base(p) + ' is too large'); continue; } texts.push(...convertEnex(await textOf(e), p, made, note)); }
        else if (/\.html?$/i.test(p)) {
          if (stems.has(dirOf(p) + stemOf(p))) continue;                  // Google Keep: the .json next to it is better
          if (e.size > 32 * 1024 * 1024) { skipped++; continue; }
          texts.push(convertHtml(await textOf(e), p, made));
        } else if (/\.json$/i.test(p) && e.size <= 64 * 1024 * 1024) {
          const t = await textOf(e);
          if (/"activeNotes"\s*:/.test(t) && e.origin !== p) simplenoteZips.add(e.origin);
          let j = null; if (/"entries"\s*:/.test(t) && /"metadata"\s*:/.test(t)) { try { j = JSON.parse(t); } catch (_) { /* not Day One */ } }
          if (j && Array.isArray(j.entries)) texts.push(...convertDayOne(j, p));
          else if (!/\.textbundle\/info\.json$/i.test(lower)) texts.push({ path: p, text: t, origin: e.origin });
        } else if (/\.csv$/i.test(p)) { skipped++; note(base(p) + ': tables (.csv, such as Notion databases) are not imported'); }
        else if (TEXT_EXT.test(p)) { if (e.size > LIMIT.md) { skipped++; continue; } texts.push({ path: p, text: null, entry: e, origin: e.origin }); }
      } catch (err) { skipped++; note(base(p) + ': ' + (err.message || 'unreadable')); }
    }
    // Simplenote exports hold every note twice (notes.json and one .txt each): keep the JSON
    const keep = texts.filter((t) => !(t.entry && /\.txt$/i.test(t.path) && simplenoteZips.has(t.origin)));
    // files a note may link to: everything that is not a note
    const byPath = new Map(), byName = new Map();
    for (const e of entries.concat(made)) { const k = e.path.toLowerCase(); byPath.set(k, e); if (!byName.has(base(k))) byName.set(base(k), e); }

    let into = null, imported = 0, batch = [], size = 0;
    const refs = [], enc = new TextEncoder(), CAP = 4 * 1024 * 1024;
    const send = async () => {
      if (!batch.length) return;
      const r = await call('import_files', { folder: opts.folder, into, files: batch });
      imported += r.notes; skipped += r.skipped; if (!into && r.folder) into = r.folder; refs.push(...(r.refs || []));
      batch = []; size = 0; status('Imported ' + imported + ' note(s)…');
    };
    for (const t of keep) {
      let text = t.text;
      if (text == null) { try { text = await textOf(t.entry); } catch (err) { skipped++; note(base(t.path) + ': ' + (err.message || 'unreadable')); continue; } }
      const item = { path: t.path, text };
      const n = enc.encode(JSON.stringify(item)).length + 2;
      if (n > CAP) { skipped++; note(base(t.path) + ' is too large'); continue; }
      if (size + n > CAP || batch.length >= 500) await send();
      batch.push(item); size += n;
    }
    await send();

    // attachments: the images and files the imported notes link to
    let attached = 0, missing = 0;
    for (const r of refs) {
      const groups = new Map();
      for (const [link, path] of r.refs) {
        const e = path.startsWith('*/') ? byName.get(path.slice(2).toLowerCase()) : (byPath.get(path.toLowerCase()) || byPath.get(decodeURI(path).toLowerCase()));
        if (!e) { missing++; continue; }
        if (!groups.has(e)) groups.set(e, []); groups.get(e).push(link);
      }
      for (const [e, links] of groups) {
        if (e.size > 4 * 1024 * 1024) { skipped++; note(base(e.path) + ' is larger than 4 MB'); continue; }
        try {
          await call('import_attachment', { note: r.note, links, name: base(e.path), data: b64url(await bytesOf(e)) });
          attached++; if (attached % 10 === 0) status('Imported ' + imported + ' note(s), ' + attached + ' attachment(s)…');
        } catch (err) { skipped++; note(base(e.path) + ': ' + (err.message || 'not attached')); }
      }
    }
    return { notes: imported, attachments: attached, skipped, missing, folder: into, problems };
  }

  root.CANImport = { run, expand, readZip, htmlToMd, convertHtml, convertEnex, convertDayOne, md5hex };
})(window);
