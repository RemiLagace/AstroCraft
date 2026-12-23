// Trier : toutes les photos, gardées ou mises de côté, avec la raison en clair.
import { attempt, del, post } from '../api.js';
import { date, duration, exposure, filterLong, label, list, num, percent, t, tn } from '../i18n.js';
import { button, details, dialog, empty, h, icon, iconButton, link, primary, progress, put, segmented, toast } from '../dom.js';
import { S, cancelJob, go, jobRunning, loadFrames, patchProject, projectPath, setProject } from '../state.js';
import { addFolder, isAutoNamed, pickFolder } from './home.js';

const READING = ['scan', 'archives', 'gallery']; // tâches qui apportent des photos
let root = null;
let tiles = new Map(); // id -> {el, frame}
let ui = {};
let only = false; // ne montrer que les photos écartées
let folded = true;
let viewer = null;
let lastProject = null;

export function render(el) {
  root = el;
  tiles = new Map();
  ui = {};
  const p = S.project;
  if (lastProject !== p.id) { lastProject = p.id; only = false; folded = true; }
  if (READING.some(jobRunning)) return scanning();
  if (!p.counts.light && !p.counts.stacked && !p.wanted) {
    el.append(empty(t('sort.empty.title'), p.folders.length ? t('sort.empty.none') : t('sort.empty.text'),
      h('div.actions', p.folders.length > 0 && folderNames(p), primary([icon('folder'), t('sort.addfolder')], add), ignored(),
        button([icon('download', 18), t('sort.gallery')], () => go('gallery')),
        button([icon('archive', 18), t('sort.archives')], () => go('archives')), button(t('sort.empty.capture'), () => go('capture')))));
    return undefined;
  }
  ui.title = h('h1');
  ui.sub = h('p.muted');
  ui.groups = h('div.groups', { class: only ? 'only-aside' : '' });
  ui.next = primary(t('sort.next'), () => go('stack'));
  put(el,
    h('div.bar', h('div', ui.title, ui.sub), ui.next),
    wantedPanel(),
    p.counts.light > 0 && h('div.tools',
      h('div.tool', h('span.tool-label', t('sort.picky')), segmented(t('sort.picky'),
        ['tolerant', 'normal', 'strict'].map((v) => ({ value: v, label: t(`picky.${v}`), title: t(`picky.${v}.help`) })),
        p.picky, setPicky)),
      h('div.tool', segmented(t('sort.show'), [
        { value: false, label: t('sort.show.all') }, { value: true, label: t('sort.show.aside') },
      ], only, (v) => { only = v; ui.groups.classList.toggle('only-aside', v); }))),
    ignored(), sources(), ui.groups);
  summary();
  fill();
  return undefined;
}
export const leave = () => { root = null; viewer?.close(); viewer = null; };

export function update(what, job) {
  if (!root) return;
  if (what === 'project' && ui.title) summary();
  if (what === 'job' && READING.includes(S.job.kind)) ui.scan ? tellScan() : redraw();
  if (what === 'jobdone' && READING.includes(job?.kind)) {
    redraw();
    if (job.kind === 'gallery') copied(job);
    else if (job.result?.failed) toast(tn('archive.failed', job.result.failed));
    if (isAutoNamed(S.project.id)) nameFromObject();
  }
}
/** Copie finie, ou arrêtée en route : les photos déjà reçues sont alors lues quand même. */
function copied({ state, project, result }) {
  if (project !== S.project.id) return;
  if (state !== 'done') { addFolder(null); return; }
  toast(tn('gallery.done', result.files, { folder: result.folder }));
  if (result.failed) toast(tn('gallery.failed', result.failed));
}
function redraw() {
  const el = root;
  el.replaceChildren();
  render(el);
}

const add = () => pickFolder(addFolder);

/** Une copie peut n'avoir apporté que des vidéos : dire où elles sont. */
const folderNames = (p) => h('ul.folder-list', p.folders.map((f) => h('li', icon('folder', 17), h('bdi', { title: f }, f))));

// --------------------------------------------------------------- lecture des photos

function scanning() {
  const title = t({ archives: 'archive.downloading', gallery: 'gallery.copying' }[S.job.kind] || 'sort.scanning');
  ui.scan = progress(S.job.progress, title);
  ui.scanText = h('p.muted');
  root.append(h('div.empty', h('h1', title), ui.scan, ui.scanText, button(t('common.cancel'), cancelJob)));
  tellScan();
}
function tellScan() {
  ui.scan.set(S.job.progress);
  ui.scanText.textContent = label2(S.job.step);
}
const label2 = (s) => t(`step.${s.code}`, s.params);

/** Le nom écrit par le télescope dans les photos vaut mieux que celui du dossier. */
async function nameFromObject() {
  const frames = S.frames || await attempt(loadFrames) || [];
  const objects = [...new Set(frames.filter((f) => f.kind === 'light' && f.object).map((f) => f.object))];
  if (objects.length === 1) attempt(() => patchProject({ name: objects[0] }));
}

// --------------------------------------------------------------- résumé

function summary() {
  const p = S.project;
  ui.title.textContent = p.counts.light ? tn('sort.kept', p.counts.kept, { total: p.counts.light }) : t('sort.nolight');
  const total = p.filters.reduce((s, f) => s + (f.exposure || 0), 0);
  ui.sub.textContent = p.counts.light ? t('sort.total', { time: duration(total) }) : '';
  ui.next.disabled = !p.counts.kept;
  ui.next.hidden = !p.counts.light;
  for (const f of p.filters) {
    const g = ui[`g:${f.filter}`];
    if (g) g.textContent = t('sort.group', { kept: f.kept, total: f.count, time: duration(f.exposure) });
  }
}

function wantedPanel() {
  const w = S.project.wanted;
  if (!w) return null;
  if (w.found >= w.total) return h('p.note', icon('check', 18), tn('wanted.complete', w.total));
  return h('section.panel.wanted',
    h('h2', w.found ? t('wanted.partial', { found: w.found, total: w.total }) : tn('wanted.none', w.total)),
    h('p', t('wanted.help')),
    h('div.actions', (w.found ? button : primary)([icon('folder'), t('wanted.choose')], add)),
    details(tn('wanted.missing', w.missing.length), !w.found && w.missing.length < 6, null,
      h('ul.names', w.missing.slice(0, 200).map((n) => h('li', n)),
        w.missing.length > 200 && h('li.muted', t('wanted.more', { n: w.missing.length - 200 })))));
}

function ignored() {
  const lines = Object.entries(S.project.ignored || {}).filter(([, n]) => n > 0)
    .map(([k, n]) => tn(`ignored.${k}`, n));
  return lines.length ? h('p.note', icon('warn', 18), h('span', lines.join(' '))) : null;
}

function sources() {
  const p = S.project;
  const kinds = ['dark', 'flat', 'bias'];
  const text = list(kinds.map((k) => tn(`count.${k}`, p.counts[k])));
  return details(t('sort.sources', { kinds: text }), !folded, (open) => { folded = !open; },
    h('div.columns',
      h('div', h('h3', t('sort.calibration')), h('p.muted', t('sort.calibration.help')),
        h('dl.kinds', kinds.map((k) => [h('dt', tn(`count.${k}`, p.counts[k])), h('dd', t(`count.${k}.help`))])),
        p.counts.stacked > 0 && h('p.muted', tn('count.stacked', p.counts.stacked))),
      h('div', h('h3', t('sort.folders')), h('p.muted', t('sort.folders.help')),
        h('ul.folder-list', p.folders.map((f) => h('li', icon('folder', 17), h('bdi', { title: f }, f),
          iconButton('close', t('sort.removefolder', { path: f }), () => removeFolder(f))))),
        h('div.actions', button([icon('plus', 17), t('sort.addfolder')], add),
          button([icon('download', 17), t('sort.gallery')], () => go('gallery')),
          button([icon('archive', 17), t('sort.archives')], () => go('archives')),
          p.folders.length > 0 && link(t('sort.rescan'), () => addFolder(null))), credits())));
}

export const credits = () => S.project.credits?.length > 0 && h('div.credits', h('h3', t('archive.credits')),
  h('p.muted', t('archive.credits.help')), h('ul', S.project.credits.map((c) => h('li', c))));

async function removeFolder(path) {
  const project = await attempt(() => del(projectPath('/folders'), { path }));
  if (project === undefined) return;
  S.frames = null;
  if (project?.counts) setProject(project);
  else await addFolder(null);
  if (root) redraw();
}

async function setPicky(picky) {
  await attempt(() => patchProject({ picky }));
  await refreshTiles();
}

// --------------------------------------------------------------- grille

async function fill() {
  const el = root;
  const frames = S.frames || await attempt(loadFrames);
  if (root !== el || !frames) return;
  const groups = new Map();
  for (const f of frames) {
    if (f.kind !== 'light') continue;
    if (!groups.has(f.filter)) groups.set(f.filter, []);
    groups.get(f.filter).push(f);
  }
  const order = S.project.filters.map((f) => f.filter);
  const names = [...groups.keys()].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  ui.groups.replaceChildren(...names.map((name) => {
    ui[`g:${name}`] = h('span.muted');
    ui[`r:${name}`] = link(t('sort.reset'), () => setKeep(groups.get(name).filter((f) => tiles.get(f.id).frame.manual).map((f) => f.id), null));
    return h('section.group', h('div.group-head', h('h2', filterLong(name)), ui[`g:${name}`], ui[`r:${name}`]),
      h('div.grid', groups.get(name).map(tile)));
  }), h('p.muted.nothing', t('sort.noaside')));
  summary();
  marks();
}

const reasons = (f) => f.problems.map((p) => label('problem', p));

function tile(frame) {
  const img = h('img', {
    src: `api/${projectPath(`/frames/${encodeURIComponent(frame.id)}/image?v=2&width=400`)}`,
    loading: 'lazy', decoding: 'async', alt: '', width: 200, height: 140,
    onerror: (e) => e.target.classList.add('broken'),
  });
  const reason = h('span.reason');
  const state = h('button.keep', { type: 'button', onclick: () => setKeep([frame.id], !tiles.get(frame.id).frame.keep) });
  const el = h('article.tile',
    h('button.thumb', { type: 'button', onclick: () => enlarge(frame.id), 'aria-label': t('sort.enlarge', { name: frame.name }) }, img, reason),
    h('div.tile-foot', shortName(frame.name), state));
  tiles.set(frame.id, { el, frame, state, reason });
  paint(frame);
  return el;
}

/** Les photos d'une série commencent pareil : un nom trop long perd son milieu, jamais sa fin. */
function shortName(name) {
  const stem = name.replace(/\.(fits?|fts)(\.fz|\.gz)?$/i, '');
  return h('span.name', { title: name }, h('span', stem.slice(0, -12)), h('span', stem.slice(-12)));
}

function paint(frame) {
  const item = tiles.get(frame.id);
  if (!item) return;
  item.frame = frame;
  item.el.classList.toggle('aside', !frame.keep);
  item.reason.textContent = frame.problems.length ? reasons(frame).join(' · ') : frame.keep ? '' : t('sort.byyou');
  item.state.replaceChildren(icon(frame.keep ? 'check' : 'plus', 15), h('span', frame.keep ? t('sort.keep') : t('sort.aside')));
  item.state.title = frame.keep ? t('sort.keep.help') : t('sort.aside.help');
}

function marks() {
  const all = [...tiles.values()].map((x) => x.frame);
  for (const f of S.project.filters) {
    const el = ui[`r:${f.filter}`];
    if (el) el.hidden = !all.some((x) => x.filter === f.filter && x.manual);
  }
  ui.groups.classList.toggle('all-kept', all.every((f) => f.keep));
}

async function setKeep(ids, keep) {
  for (const id of ids) { // réponse immédiate à l'écran, confirmée ensuite par le serveur
    const { frame } = tiles.get(id);
    if (keep !== null) paint({ ...frame, keep, manual: true });
  }
  viewer?.paint();
  const project = await attempt(() => post(projectPath('/frames'), { ids, keep }));
  if (project?.counts) setProject(project);
  if (keep === null || !project) return refreshTiles();
  if (S.frames) S.frames = S.frames.map((f) => (ids.includes(f.id) ? { ...f, keep, manual: true } : f));
  marks();
  return undefined;
}

async function refreshTiles() {
  const frames = await attempt(loadFrames);
  if (!root || !frames) return;
  frames.forEach(paint);
  marks();
}

// --------------------------------------------------------------- agrandissement

function enlarge(id) {
  const ids = [...tiles.keys()].filter((k) => !only || !tiles.get(k).frame.keep);
  let at = ids.indexOf(id);
  const img = h('img', { alt: '' });
  const facts = h('dl.facts');
  const why = h('p.why');
  const keep = button('', () => setKeep([ids[at]], !tiles.get(ids[at]).frame.keep));
  const step = (d) => { at = (at + d + ids.length) % ids.length; load(); };
  const box = dialog('', h('div.viewer',
    h('div.viewer-img', img,
      iconButton('left', t('common.previous'), () => step(-1), { class: 'prev' }),
      iconButton('right', t('common.next'), () => step(1), { class: 'next' })),
    h('aside', why, facts, keep)), { wide: true, className: 'full', onclose: () => { viewer = null; tiles.get(ids[at])?.el.querySelector('.thumb').focus(); } });
  box.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowLeft') step(-1);
    else if (e.key === 'ArrowRight') step(1);
    else if (e.key === 'k' || e.key === 'K' || e.key === 'g' || e.key === 'G') keep.click();
  });
  function load() {
    img.src = `api/${projectPath(`/frames/${encodeURIComponent(ids[at])}/image?v=2&width=1600`)}`;
    viewer.paint();
  }
  viewer = {
    close: () => box.close(),
    paint() {
      const f = tiles.get(ids[at]).frame;
      const m = f.measure;
      box.querySelector('h2').textContent = f.name;
      why.className = `why ${f.keep ? '' : 'aside'}`;
      why.textContent = f.problems.length ? f.problems.map((p) => label('problem.long', p)).join(' ')
        : f.keep ? t('sort.good') : t('sort.byyou');
      keep.replaceChildren(icon(f.keep ? 'close' : 'check', 18), f.keep ? t('sort.setaside') : t('sort.bringback'));
      const fact = (k, v) => v && [h('dt', t(`fact.${k}`)), h('dd', v)];
      facts.replaceChildren(...[
        fact('filter', filterLong(f.filter)), fact('exposure', exposure(f.exposure)), fact('date', date(f.date)),
        m && fact('stars', num(m.stars)), m?.hfd && fact('hfd', t('unit.px', { n: m.hfd })),
        m?.round && fact('round', percent(m.round)), fact('size', t('fact.size.value', { w: f.width, h: f.height })),
      ].flat().filter(Boolean));
    },
  };
  load();
}
