/* SPDX-License-Identifier: AGPL-3.0-only */
/* SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors */
/* CtrlAltNotes UI: history, templates and the daily note, quick switcher, graph, import. */
import { A, S, clear, h, toast } from './core.js';
import { allEntries, flush, openNote, sheet, tkey } from './editor.js';
import { tr } from './i18n.js';
import { refresh } from './menus.js';
import { loadTree } from './screens.js';
import { renderTree } from './sidebar.js';

/* ---------- note history ---------- */
export async function showHistory(id) {
  await flush();
  let revs; try { revs = await A('revisions', { id }); } catch (e) { toast(e.message); return; }
  const view = h('div', { class: 'md hview', 'aria-label': tr('Version preview') }, h('p', { class: 'hint' }, revs.length ? tr('Choose a version.') : tr('No earlier versions yet. A version is kept at most every 10 minutes while you edit.')));
  const restore = h('button', { type: 'button', class: 'primary', disabled: true }, tr('Restore this version'));
  let chosen = null;
  const list = h('div', { class: 'hlist', role: 'listbox', 'aria-label': tr('Versions') }, ...revs.map((r) => {
    const b = h('button', { type: 'button', role: 'option', onclick: async () => {
      list.querySelectorAll('.sel').forEach((x) => x.classList.remove('sel')); b.classList.add('sel');
      const v = await A('get_revision', { id: r.id }); chosen = r.id; restore.disabled = false;
      clear(view); view.append(h('h3', {}, v.title || tr('Untitled')), window.renderMarkdown(v.body));
    } }, new Date(r.created).toLocaleString(), h('small', {}, ' · ' + tr('{n} characters', { n: r.chars })));
    return b;
  }));
  const ov = h('div', { class: 'ov' }, h('div', { class: 'dlg wide', role: 'dialog', 'aria-label': tr('History') },
    h('div', { class: 'dhead' }, h('h2', {}, tr('History')), h('button', { 'aria-label': tr('Close history'), onclick: () => ov.remove() }, tr('Close'))),
    h('div', { class: 'hgrid' }, list, view), h('div', { class: 'btns' }, restore)));
  restore.addEventListener('click', async () => {
    try { const r = await A('restore_revision', { id: chosen }); ov.remove(); await refresh(); await openNote(r.id); toast(tr('Version restored. The text it replaced is kept in the history.')); }
    catch (e) { toast(e.message); }
  });
  ov.addEventListener('click', (e) => { e.stopPropagation(); if (e.target === ov) ov.remove(); });
  ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') ov.remove(); });
  document.body.append(ov);
}

/* ---------- templates and the daily note ---------- */
export const topFolder = (name) => (S.tree?.folders || []).find((f) => f.name.trim().toLowerCase() === name.toLowerCase());
export const templates = () => (topFolder('Templates')?.notes || []);
export const pad2 = (n) => String(n).padStart(2, '0');
export const today = () => { const d = new Date(); return d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate()); };
export function fillTemplate(body, title) {
  const d = new Date(), time = pad2(d.getHours()) + ':' + pad2(d.getMinutes());
  return String(body).replace(/\{\{\s*(date|time|title)\s*\}\}/g, (_, k) => (k === 'date' ? today() : k === 'time' ? time : title));
}
export async function openToday() {
  await flush();
  try {
    const day = today();
    let folder = topFolder('Daily notes');
    if (!folder) { await A('create_folder', { name: 'Daily notes' }); await loadTree(); folder = topFolder('Daily notes'); }
    const found = (folder.notes || []).find((n) => n.title === day);
    if (found) { S.open.add(folder.id); await renderTree(); return openNote(found.id); }
    const tpl = templates().find((t) => t.title.trim().toLowerCase() === 'daily');
    const body = tpl ? fillTemplate((await A('get_note', { id: tpl.id })).body, day) : '# ' + day + '\n\n';
    const r = await A('create_note', { title: day, parent: folder.id, body });
    S.open.add(folder.id); await refresh(); await openNote(r.id);
  } catch (e) { toast(e.message); }
}

/* ---------- quick switcher (Ctrl/Cmd+O) ---------- */
export function fuzzy(q, t) {           // every typed character, in order; earlier and tighter matches score higher
  q = q.toLowerCase(); t = t.toLowerCase(); let i = 0, score = 0, last = -1;
  for (let k = 0; k < t.length && i < q.length; k++) if (t[k] === q[i]) { score += last === k - 1 ? 3 : 1; if (k === 0) score += 2; last = k; i++; }
  return i === q.length ? score - t.length / 100 : -1;
}
export async function openSwitcher() {
  if (S.view !== 'main' || document.querySelector('.switcher')) return;
  await flush();
  let items = allEntries();
  try { items = items.concat(await A('archive')); } catch (_) { /* fine */ }
  const input = h('input', { type: 'text', placeholder: tr('Go to note…'), 'aria-label': tr('Go to note'), autocomplete: 'off' });
  const list = h('div', { class: 'swlist', role: 'listbox', 'aria-label': tr('Matching notes') });
  let hits = [], cur = 0;
  const paintList = () => {
    const q = input.value.trim();
    hits = (q ? items.map((n) => [fuzzy(q, n.title || tr('Untitled')), n]).filter((x) => x[0] >= 0).sort((a, b) => b[0] - a[0]).map((x) => x[1]) : items.slice().sort((a, b) => b.modified - a.modified)).slice(0, 12);
    if (q && !hits.some((n) => tkey(n.title) === tkey(q))) hits.push({ create: q });
    cur = Math.min(cur, hits.length - 1); clear(list);
    hits.forEach((n, k) => list.append(h('div', { class: 'swrow' + (k === cur ? ' sel' : ''), role: 'option', 'aria-selected': String(k === cur), onclick: () => pick(k) },
      n.create ? tr('Create note “{title}”', { title: n.create }) : (n.title || tr('Untitled')), n.archived ? h('span', { class: 'count' }, tr('archived')) : null)));
  };
  const close = () => ov.remove();
  const pick = async (k) => {
    const n = hits[k]; if (!n) return; close();
    if (n.create) { const r = await A('create_note', { title: n.create }); await refresh(); await openNote(r.id); } else await openNote(n.id);
  };
  input.addEventListener('input', () => { cur = 0; paintList(); });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); cur = Math.min(cur + 1, hits.length - 1); paintList(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); cur = Math.max(cur - 1, 0); paintList(); }
    else if (e.key === 'Enter') { e.preventDefault(); pick(cur); }
    else if (e.key === 'Escape') close();
  });
  const ov = h('div', { class: 'ov swov' }, h('div', { class: 'dlg switcher', role: 'dialog', 'aria-label': tr('Go to note') }, input, list));
  ov.addEventListener('click', (e) => { e.stopPropagation(); if (e.target === ov) close(); });
  document.body.append(ov); paintList(); input.focus();
}

/* ---------- graph of linked notes (built in memory, drawn with DOM calls) ---------- */
export async function openGraph() {
  await flush();
  let g; try { g = await A('graph'); } catch (e) { toast(e.message); return; }
  const SVGN = 'http://www.w3.org/2000/svg', W = 900, H = 600;
  const showAll = h('input', { type: 'checkbox', id: 'g-all' });
  const svg = document.createElementNS(SVGN, 'svg'); svg.setAttribute('viewBox', '0 0 ' + W + ' ' + H); svg.setAttribute('class', 'graph'); svg.setAttribute('role', 'group');   // not "img": its notes must stay reachable as links
  svg.setAttribute('aria-label', tr('Graph of {notes} notes and {links} links', { notes: g.nodes.length, links: g.edges.length }));
  const se = (tag, attrs, text) => { const e = document.createElementNS(SVGN, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v)); if (text != null) e.textContent = text; return e; };
  const draw = () => {
    while (svg.firstChild) svg.removeChild(svg.firstChild);
    let nodes = g.nodes.filter((n) => showAll.checked || n.links > 0);
    if (nodes.length > 400) nodes = nodes.slice().sort((a, b) => b.links - a.links).slice(0, 400);
    const ids = new Map(nodes.map((n, k) => [n.id, k]));
    const edges = g.edges.filter(([a, b]) => ids.has(a) && ids.has(b)).map(([a, b]) => [ids.get(a), ids.get(b)]);
    if (!nodes.length) { svg.append(se('text', { x: W / 2, y: H / 2, class: 'viz-l viz-c' }, tr('No links yet. Link notes with [[Note title]].'))); return; }
    // force layout: spring along links, repulsion between all notes, a pull to the centre
    const P = nodes.map((_, k) => ({ x: W / 2 + 200 * Math.cos(k * 2.4) * Math.sqrt((k + 1) / nodes.length), y: H / 2 + 200 * Math.sin(k * 2.4) * Math.sqrt((k + 1) / nodes.length), vx: 0, vy: 0 }));
    const iters = nodes.length > 200 ? 120 : 260;
    for (let it = 0; it < iters; it++) {
      const t = 1 - it / iters;
      for (let a = 0; a < P.length; a++) for (let b = a + 1; b < P.length; b++) {
        let dx = P[a].x - P[b].x, dy = P[a].y - P[b].y; const d2 = dx * dx + dy * dy + 0.01, f = 1800 / d2;
        dx *= f; dy *= f; P[a].vx += dx; P[a].vy += dy; P[b].vx -= dx; P[b].vy -= dy;
      }
      for (const [a, b] of edges) { const dx = P[b].x - P[a].x, dy = P[b].y - P[a].y, d = Math.sqrt(dx * dx + dy * dy) + 0.01, f = (d - 90) * 0.02; P[a].vx += dx / d * f * d / 10; P[a].vy += dy / d * f * d / 10; P[b].vx -= dx / d * f * d / 10; P[b].vy -= dy / d * f * d / 10; }
      for (const p of P) { p.vx += (W / 2 - p.x) * 0.004; p.vy += (H / 2 - p.y) * 0.004; const m = Math.min(12 * t + 0.5, Math.hypot(p.vx, p.vy)); const v = Math.hypot(p.vx, p.vy) || 1; p.x += p.vx / v * m; p.y += p.vy / v * m; p.vx *= 0.5; p.vy *= 0.5;
        p.x = Math.max(20, Math.min(W - 20, p.x)); p.y = Math.max(20, Math.min(H - 20, p.y)); }
    }
    for (const [a, b] of edges) svg.append(se('line', { x1: P[a].x.toFixed(1), y1: P[a].y.toFixed(1), x2: P[b].x.toFixed(1), y2: P[b].y.toFixed(1), class: 'gedge' }));
    nodes.forEach((n, k) => {
      const gnode = se('g', { class: 'gnode' + (n.id === S.sel ? ' cur' : ''), tabindex: 0, role: 'link', 'aria-label': n.title || tr('Untitled') });
      gnode.append(se('circle', { cx: P[k].x.toFixed(1), cy: P[k].y.toFixed(1), r: Math.min(14, 4 + Math.sqrt(n.links) * 2.2) }));
      gnode.append(se('text', { x: P[k].x.toFixed(1), y: (P[k].y - 10 - Math.min(10, Math.sqrt(n.links) * 2.2)).toFixed(1), class: 'viz-l viz-c' }, (n.title || tr('Untitled')).slice(0, 28)));
      const go = () => { ov.remove(); openNote(n.id); };
      gnode.addEventListener('click', go); gnode.addEventListener('keydown', (e) => { if (e.key === 'Enter') go(); });
      svg.append(gnode);
    });
  };
  showAll.addEventListener('change', draw);
  const ov = h('div', { class: 'ov' }, h('div', { class: 'dlg wide gdlg', role: 'dialog', 'aria-label': tr('Graph') },
    h('div', { class: 'dhead' }, h('h2', {}, tr('Graph')), h('label', { class: 'chk', for: 'g-all' }, showAll, ' ' + tr('Show notes without links')), h('button', { 'aria-label': tr('Close graph'), onclick: () => ov.remove() }, tr('Close'))),
    svg, h('div', { class: 'hint' }, tr('{notes} notes · {links} links. Click a note to open it. Locked and archived notes are not shown.', { notes: g.nodes.length, links: g.edges.length }))));
  ov.addEventListener('click', (e) => { e.stopPropagation(); if (e.target === ov) ov.remove(); });
  ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') ov.remove(); });
  document.body.append(ov); draw();
}

/* ---------- import from other apps: the page reads the chosen files, the vault encrypts them ---------- */
export async function importNotes() {
  await flush();
  const exts = '.md,.markdown,.mdown,.txt,.text,.json,.zip,.enex,.html,.htm,.bear2bk';
  const pickFiles = h('input', { type: 'file', multiple: true, accept: exts, hidden: true, 'aria-label': tr('Choose files to import') });
  const pickDir = h('input', { type: 'file', multiple: true, webkitdirectory: true, hidden: true, 'aria-label': tr('Choose a folder to import') });
  const status = h('div', { class: 'hint', role: 'status' }, tr('Nothing chosen yet.'));
  const details = h('ul', { class: 'hint' });
  let busy = false;
  const run = async (files) => {
    if (busy || !files.length) return; busy = true; clear(details);
    // named after what was imported, so imports from several apps stay apart
    const top = (files[0].webkitRelativePath || '').split('/')[0];
    const label = top || (files.length === 1 ? files[0].name : tr('{n} files', { n: files.length }));
    const name = tr('{name} (imported {day})', { name: label.slice(0, 120), day: today() });
    try {
      const r = await window.CANImport.run(files, A, { folder: name, status: (t) => { status.textContent = t; } });
      await refresh(); if (r.folder) { S.open.add(r.folder); await renderTree(); }
      status.textContent = !r.notes ? tr('No notes found in what you chose.')
        : r.attachments ? tr('Imported {notes} note(s) and {files} attachment(s) into “{folder}”.', { notes: r.notes, files: r.attachments, folder: name })
          : tr('Imported {notes} note(s) into “{folder}”.', { notes: r.notes, folder: name });
      if (r.skipped) status.textContent += ' ' + tr('Skipped {n} file(s) or entries that were empty, too large or not notes.', { n: r.skipped });
      if (r.missing) status.textContent += ' ' + tr('{n} linked file(s) were not in the export.', { n: r.missing });
      for (const p of r.problems) details.append(h('li', {}, p));
    } catch (e) { status.textContent = tr('Import stopped: {reason}.', { reason: e.message || tr('error') }); }
    finally { busy = false; pickFiles.value = ''; pickDir.value = ''; }
  };
  pickFiles.addEventListener('change', () => run([...pickFiles.files]));
  pickDir.addEventListener('change', () => run([...pickDir.files]));
  const ov = h('div', { class: 'ov' }, h('div', { class: 'dlg wide', role: 'dialog', 'aria-label': tr('Import notes') },
    h('div', { class: 'dhead' }, h('h2', {}, tr('Import notes')), h('button', { 'aria-label': tr('Close import'), onclick: () => ov.remove() }, tr('Close'))),
    h('div', { class: 'hint' }, tr('Choose an export from another notes app: a .zip, an Evernote .enex, or a folder. Notes go into a new folder, with their folders, tags, images and attachments. Nothing leaves this device; everything is encrypted as it is imported.')),
    h('div', { class: 'hint' }, tr('Works with Evernote, Notion, Obsidian, Apple Notes (via an exporter), Google Keep, OneNote (via an exporter), Joplin, Bear, Standard Notes, Simplenote, Day One, Drafts, Zoho Notebook, Logseq, Notesnook, UpNote, iA Writer and any folder of Markdown, text or HTML files. Step-by-step instructions for each app are in the user guide.')),
    h('div', { class: 'btnrow' }, h('button', { type: 'button', onclick: () => { sheet(true); pickFiles.click(); } }, tr('Choose files…')), h('button', { type: 'button', onclick: () => { sheet(true); pickDir.click(); } }, tr('Choose a folder…'))),
    pickFiles, pickDir, status, details));
  ov.addEventListener('click', (e) => { e.stopPropagation(); if (e.target === ov) ov.remove(); });
  ov.addEventListener('keydown', (e) => { if (e.key === 'Escape') ov.remove(); });
  document.body.append(ov);
}
