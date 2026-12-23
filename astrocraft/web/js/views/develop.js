// Embellir : la chaîne d'étapes visible, l'image en grand, et les réglages de l'étape choisie.
import { errorText, image, post } from '../api.js';
import { duration, filterLong, label, num, t, tn } from '../i18n.js';
import { button, details, empty, h, icon, iconButton, link, primary, progress, segmented, svg, toggle } from '../dom.js';
import { S, cancelJob, go, jobRunning, loadFrames, projectPath } from '../state.js';
import { R, defaults, edit, flush, loadRecipe, redo, undo } from '../recipe.js';
import { ZERO, cropTool, isCropped } from '../crop.js';
import { zonesTool } from '../zones.js';
import { palettePanel } from '../palettes.js';
import { build, opticsText, stepText } from './stack.js';

const HEAVY = ['photos', 'stack', 'optics', 'starless'];
const SPLIT = 'stars'; // l'étape où les étoiles rejoignent la nébuleuse
const D = { id: null };
const FRESH = { node: 'light', view: null, states: {}, ms: null, loupe: null, before: null, shown: null, asked: null, thumbs: {}, thumbKey: null, balance: false, glow: false, auto: null, place: null, size: null };
let root = null;
let ui = {};
let resize = null;
let frame = 0;
let comparing = false;

const stepOf = (id) => S.project.steps.find((s) => s.id === id);
const cropping = () => D.node === 'crop';
const isOff = (id) => R.value.off.includes(id);
/** La lueur enlevée se regarde depuis l'étape « Fond du ciel », si celle-ci enlève quelque chose. */
const hasGlow = () => D.node === 'gradient' && R.value.gradient > 0 && !isOff('gradient');
const glowing = () => D.glow && hasGlow();
const seen = () => (glowing() ? 'glow' : D.view);
const [CUSTOM_SKY, AUTO_SKY] = [4, 5];
const doubtful = () => R.value.gradient === AUTO_SKY && hasGlow() && Boolean(D.auto?.[0]);
const circling = () => D.node === 'gradient' && R.value.gradient === CUSTOM_SKY && !isOff('gradient');

export function render(el) {
  root = el;
  ui = {};
  if (!S.project.built.length) {
    el.append(empty(t('develop.title'), t('develop.notstacked'), primary(t('develop.gostack'), () => go('stack'))));
    return;
  }
  loadRecipe();
  if (D.id !== S.project.id) {
    for (const url of [D.shown, D.before?.url]) if (url) URL.revokeObjectURL(url);
    Object.assign(D, FRESH, { id: S.project.id });
  }
  D.asked = null; // les piles ont pu changer depuis la dernière visite
  comparing = false;
  ui.photo = h('div.photo', {
    tabindex: 0, role: 'group', 'aria-label': t('develop.image.help'), onclick: openLoupe, onkeydown: loupeKeys,
  });
  ui.note = h('div.view-note', { hidden: true });
  ui.busy = h('div.busy-bar', { hidden: true });
  ui.loupe = h('figure.loupe', { hidden: true });
  ui.undo = iconButton('undo', t('develop.undo'), undo);
  ui.redo = iconButton('redo', t('develop.redo'), redo);
  ui.compare = h('button.btn.small', {
    type: 'button', title: t('develop.compare.help'), 'aria-pressed': 'false',
    onpointerdown: (e) => { e.currentTarget.setPointerCapture(e.pointerId); compare(true); },
    onpointerup: () => compare(false), onpointercancel: () => compare(false),
    onkeydown: (e) => { if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) { e.preventDefault(); compare(true); } },
    onkeyup: () => compare(false), onblur: () => compare(false), oncontextmenu: (e) => e.preventDefault(),
  }, icon('compare', 17), t('develop.compare'));
  ui.zoom = h('button.btn.small', {
    type: 'button', title: t('develop.loupe.help'), onclick: () => (D.loupe ? closeLoupe() : loupeAt(0.5, 0.5)),
  }, icon('loupe', 17), t('develop.loupe'));
  ui.stale = h('div.stale', { hidden: true });
  ui.graph = h('div.graph', { role: 'group', 'aria-label': t('develop.chain') });
  ui.legend = h('div.legend');
  ui.styles = h('div.styles');
  ui.panel = h('section.settings');
  ui.crop = cropTool(() => ui.photo?.querySelector('img'), () => D.size);
  ui.zones = zonesTool(() => ui.photo?.querySelector('img'), () => D.place);
  el.append(h('div.develop',
    h('div.stage-photo', ui.busy, ui.photo, ui.note, ui.loupe, h('div.photo-tools', ui.undo, ui.redo, ui.compare, ui.zoom)),
    h('div.side', ui.styles, ui.panel, h('div.side-foot', primary([t('develop.next'), icon('right', 18)], () => go('share')))),
    h('div.chain', ui.stale, h('div.chain-scroll', ui.graph), ui.legend)));
  drawGraph();
  drawStyles();
  drawPanel();
  sync();
  resize = new ResizeObserver(() => { wires(); overlays(); });
  resize.observe(ui.graph);
  resize.observe(ui.photo);
  showThumbs();
  photoThumb();
  window.addEventListener('keydown', shortcuts);
  if (D.shown) showImage(D.shown);
  if (D.loupe && !cropping()) loupeAt(D.loupe.x, D.loupe.y);
  refresh();
  loadThumbs();
}

export function leave() {
  root = null;
  clearTimeout(thumbTimer);
  resize?.disconnect();
  window.removeEventListener('keydown', shortcuts);
  flush();
}

export function update(what, data) {
  if (!root || !ui.graph) return;
  if (what === 'recipe') { sync(); refresh(); soonThumbs(); }
  if (what === 'project') sync();
  if (what === 'job') drawStale();
  if (what === 'jobdone') {
    drawStale();
    if (data?.kind === 'build' && data.state === 'done') {
      D.before = null;
      D.asked = null;
      D.auto = null;
      drawPanel();
      sync();
      refresh();
      loadThumbs();
      photoThumb();
    }
  }
}

function shortcuts(e) {
  if (document.querySelector('dialog[open]')) return;
  if (e.key === 'Escape' && D.loupe) closeLoupe();
  if (!(e.ctrlKey || e.metaKey) || e.altKey || e.target.matches('input:not([type=range], [type=radio]), textarea')) return;
  const key = e.key.toLowerCase();
  if (key === 'z') { e.preventDefault(); if (e.shiftKey) redo(); else undo(); }
  if (key === 'y') { e.preventDefault(); redo(); }
}

// --------------------------------------------------------------- image : une demande à la fois, la dernière gagne

let busy = false;
let dirty = false;

/** Pendant le recadrage, l'image arrive entière : le cadre est dessiné par-dessus. */
const asked = (recipe) => ({ recipe: cropping() ? { ...recipe, ...ZERO } : recipe, ...(seen() && { view: seen() }) });

async function refresh() {
  if (busy) { dirty = true; return; }
  busy = true;
  const slow = setTimeout(() => { if (ui.busy) ui.busy.hidden = false; }, 250);
  try {
    do {
      dirty = false;
      const id = D.id;
      const body = asked(R.value);
      const key = JSON.stringify(body);
      if (key !== D.asked) {
        const r = await image(projectPath('/preview'), body);
        const blob = await r.blob();
        if (id !== D.id) { dirty = Boolean(root); continue; }
        const computed = (r.headers.get('X-Computed') || '').split(',').map((s) => s.trim());
        D.asked = key;
        D.ms = Number(r.headers.get('X-Ms')) || 0;
        const size = (r.headers.get('X-Size') || '').split(',').map(Number);
        // Pendant le recadrage, l'aperçu est entier : cette taille est celle avant les marges
        D.size = size.length === 2 && size.every((v) => v > 0) ? size : null;
        const place = (r.headers.get('X-Place') || '').split(',').map(Number);
        D.place = place.length === 7 && place.every(Number.isFinite) ? place : null;
        // Gardé hors du mode « auto » : son cercle sert encore si l'on passe à « sur mesure »
        const auto = (r.headers.get('X-Auto') || '').split(',').map(Number);
        if (auto.length === 4 && auto.every(Number.isFinite)) D.auto = auto;
        D.states = Object.fromEntries(S.project.steps.map((s) => [s.id, computed.includes(s.id) ? 'fresh' : 'reused']));
        const old = D.shown;
        D.shown = URL.createObjectURL(blob);
        if (root && !comparing) await showImage(D.shown);
        if (old) URL.revokeObjectURL(old);
      } else {
        D.ms = 0; // déplacer le cadre ne demande rien au serveur
        D.states = {};
      }
      fail(null);
      if (root && ui.graph) sync();
      if (D.loupe && !cropping() && !dirty && root) loadLoupe();
    } while (dirty && root);
  } catch (e) {
    D.asked = null;
    fail(e);
  } finally {
    busy = false;
    clearTimeout(slow);
    if (ui.busy) ui.busy.hidden = true;
  }
  if (dirty && root) refresh();
}

function fail(error) {
  ui.error = error;
  if (root && ui.note) drawNote();
}

/** Décode avant de remplacer : pas de clignotement pendant qu'on glisse un curseur. */
async function showImage(url) {
  const img = new Image();
  img.src = url;
  img.alt = t('develop.image.alt', { name: S.project.name });
  img.draggable = false;
  try { await img.decode(); } catch { return; }
  if (!root || !ui.photo || (comparing && url !== D.before?.url)) return;
  const old = ui.photo.querySelector('img');
  if (old) old.replaceWith(img);
  else ui.photo.prepend(img);
  overlays();
}

/** Cadre et repère de loupe suivent la place exacte de l'image à l'écran. */
function overlays() {
  if (!root || !ui.photo) return;
  const on = cropping() && !comparing;
  if (on && !ui.crop.overlay.isConnected) ui.photo.append(ui.crop.overlay);
  if (!on) ui.crop.overlay.remove();
  ui.crop.place();
  const round = circling() && !comparing;
  if (round && !ui.zones.overlay.isConnected) ui.photo.append(ui.zones.overlay);
  if (!round) ui.zones.overlay.remove();
  ui.zones.place();
  ui.photo.classList.toggle('cropping', cropping());
  ui.zoom.disabled = cropping();
  ui.loupe.hidden = !D.loupe || cropping();
  const img = ui.photo.querySelector('img');
  if (!ui.mark || !img || !D.loupe) return;
  ui.mark.hidden = cropping();
  Object.assign(ui.mark.style, {
    left: `${img.offsetLeft + D.loupe.x * img.offsetWidth}px`, top: `${img.offsetTop + D.loupe.y * img.offsetHeight}px`,
  });
}

async function compare(on) {
  if (comparing === on || !root) return;
  comparing = on;
  ui.compare.setAttribute('aria-pressed', String(on));
  drawNote();
  overlays();
  if (!on) { if (D.shown) showImage(D.shown); return; }
  // « Avant » = même cadrage et mêmes couleurs, mais toutes les étapes facultatives sautées
  const same = Object.fromEntries(['palette', 'mix', 'base', 'optics', ...Object.keys(stepOf('crop').params)].map((k) => [k, R.value[k]]));
  const { recipe } = asked({ ...defaults(), ...same, off: S.project.steps.filter((s) => s.can_skip).map((s) => s.id) });
  const key = JSON.stringify(recipe);
  if (D.before?.key !== key) {
    try {
      const blob = await (await image(projectPath('/preview'), { recipe })).blob();
      if (D.before) URL.revokeObjectURL(D.before.url);
      D.before = { key, url: URL.createObjectURL(blob) };
    } catch (e) { fail(e); return; }
  }
  if (comparing) showImage(D.before.url);
}

function drawNote() {
  const text = ui.error ? errorText(ui.error) : comparing ? t('develop.before')
    : glowing() ? t('develop.glow.viewing') : D.view ? t('develop.viewing', { step: t(`node.${D.view}`) }) : '';
  ui.note.hidden = !text;
  ui.note.replaceChildren(h('span', text), !ui.error && !comparing && seen() ? link(t('develop.viewfinal'), () => setView(null)) : '');
}

function setView(step) {
  D.view = step;
  D.glow = false;
  sync();
  refresh();
}

// --------------------------------------------------------------- loupe 1:1

function openLoupe(e) {
  const img = ui.photo.querySelector('img');
  if (!img || comparing || cropping()) return;
  const box = img.getBoundingClientRect();
  const x = (e.clientX - box.left) / box.width;
  const y = (e.clientY - box.top) / box.height;
  if (x >= 0 && x <= 1 && y >= 0 && y <= 1) loupeAt(x, y);
}
function loupeAt(x, y) {
  D.loupe = { x: Math.min(Math.max(x, 0), 1), y: Math.min(Math.max(y, 0), 1) };
  if (!ui.mark) { ui.mark = h('i.mark'); ui.photo.append(ui.mark); }
  if (!ui.loupe.firstChild) ui.loupe.append(h('div.loupe-img'), h('figcaption', t('develop.loupe.title'), iconButton('close', t('common.close'), closeLoupe)));
  ui.loupe.classList.toggle('left', D.loupe.x > 0.5);
  overlays();
  if (!busy) loadLoupe(); // sinon l'aperçu en cours la demandera à la fin
}
function closeLoupe() {
  D.loupe = null;
  ui.mark?.remove();
  ui.mark = null;
  overlays();
}
function loupeKeys(e) {
  if (cropping()) return;
  const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
  if (e.key === 'Enter' && !D.loupe) loupeAt(0.5, 0.5);
  if (!d || !D.loupe) return;
  e.preventDefault();
  loupeAt(D.loupe.x + d[0] * 0.04, D.loupe.y + d[1] * 0.04);
}
let loupeBusy = false;
let loupeDirty = false;
async function loadLoupe() {
  if (loupeBusy) { loupeDirty = true; return; }
  loupeBusy = true;
  try {
    do {
      loupeDirty = false;
      const body = { recipe: R.value, ...D.loupe, width: 460, height: 320, ...(seen() && { view: seen() }) };
      const blob = await (await image(projectPath('/loupe'), body)).blob();
      if (!D.loupe || !root) break;
      const url = URL.createObjectURL(blob);
      const img = h('img', { alt: t('develop.loupe.title'), src: url });
      await img.decode().catch(() => {});
      ui.loupe?.querySelector('.loupe-img')?.replaceChildren(img);
      URL.revokeObjectURL(url);
    } while (loupeDirty);
  } catch (e) {
    fail(e);
  } finally {
    loupeBusy = false;
  }
}

// --------------------------------------------------------------- la chaîne

function drawGraph() {
  ui.nodes = {};
  ui.wires = svg('svg', { class: 'wires', 'aria-hidden': 'true' });
  ui.starlane = h('div.starlane', h('span', t('develop.starlane')));
  ui.graph.replaceChildren(ui.wires, ...HEAVY.map(node),
    h('div.branches', h('div.sky', S.project.steps.filter((s) => s.id !== SPLIT).map((s) => node(s.id))), ui.starlane), node(SPLIT));
}

function node(id) {
  const step = stepOf(id);
  const name = t(`node.${id}`);
  const n = { value: h('span.value'), state: h('i.state') };
  n.main = h('button.node-main', { type: 'button', onclick: () => select(id) }, h('span.node-name', name), n.value);
  n.thumb = h('span.node-thumb');
  n.main.prepend(n.thumb);
  n.eye = id === 'photos' ? null
    : iconButton('eye', t('develop.eye', { step: name }), () => setView(D.view === id ? null : id), { class: 'eye' });
  n.skip = step?.can_skip ? toggle(t('develop.switch', { step: name }), true, () => switchStep(id)) : null;
  n.el = h('div.node', { class: step ? '' : 'heavy' }, n.main, n.state, n.eye, n.skip);
  ui.nodes[id] = n;
  return n.el;
}

// Vignettes : l'image après chaque étape. Elles attendent que l'utilisateur ait fini de bouger.
let thumbTimer = null;
let thumbBusy = false;
const thumbKey = () => JSON.stringify([D.id, S.project.built, R.value]);

function soonThumbs() {
  clearTimeout(thumbTimer);
  thumbTimer = setTimeout(loadThumbs, 600);
}
async function loadThumbs() {
  const key = thumbKey();
  if (!root || thumbBusy || key === D.thumbKey) return;
  thumbBusy = true;
  try {
    const found = await post(projectPath('/steps'), { recipe: R.value, width: 160 });
    if (root && key === thumbKey()) { // sinon la réponse est déjà périmée
      D.thumbKey = key;
      D.thumbs = Object.fromEntries(found.map((x) => [x.id, x.image]));
      showThumbs();
    }
  } catch { /* les vignettes sont un confort : l'aperçu signale déjà les pannes */
    return;
  } finally {
    thumbBusy = false;
  }
  if (root && thumbKey() !== key) soonThumbs();
}
function setThumb(id, src) {
  const box = ui.nodes?.[id]?.thumb;
  if (!box || !src) return;
  if (box.firstChild) box.firstChild.src = src;
  else box.append(h('img', { src, alt: '' }));
}
const showThumbs = () => Object.entries(D.thumbs).forEach(([id, src]) => setThumb(id, src));
async function photoThumb() {
  const el = root;
  const frames = S.frames || await loadFrames().catch(() => []);
  const first = frames.find((f) => f.kind === 'light' && f.keep);
  if (root === el && first) setThumb('photos', `api/${projectPath(`/frames/${encodeURIComponent(first.id)}/image?v=2&width=400`)}`);
}

function select(id) {
  const before = [cropping(), seen()].join();
  D.node = id;
  if (id !== 'gradient') D.glow = false;
  drawPanel();
  sync();
  ui.panel.scrollTop = 0;
  ui.nodes[id].el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  if (before !== [cropping(), seen()].join()) refresh();
}

function switchStep(id) {
  edit({ off: isOff(id) ? R.value.off.filter((s) => s !== id) : [...R.value.off, id] });
}

function keyValue(id) {
  const r = R.value;
  const p = S.project;
  switch (id) {
    case 'photos': return tn('count.photos', p.counts.kept);
    case 'stack': return duration(p.filters.reduce((s, f) => s + (f.exposure || 0), 0));
    case 'optics': return opticsText(r.optics);
    case 'starless': return tn('count.filters', p.heavy.filters.length || p.built.length);
    case 'crop': return r.angle ? `${num(r.angle, 1).replace('-', '−')}°` : isCropped(r) ? t('value.cropped') : r.autocrop ? t('value.auto') : t('value.full');
    case 'gradient': return r.gradient === CUSTOM_SKY ? t('value.circles') : t(`gradient.${r.gradient}`);
    case 'palette': return label('palette.short', r.palette);
    case 'light': return num(r.brightness);
    case 'colour': return num(r.saturation);
    case 'tone': return num(r.contrast);
    default: return num(r[id] ?? 0);
  }
}

/** Remet à jour tout ce qui dépend de la recette, sans reconstruire l'écran. */
function sync() {
  const { heavy, steps } = S.project;
  const order = [...HEAVY, ...steps.map((s) => s.id)];
  const place = (id) => order.indexOf(id);
  const viewAt = glowing() ? place('gradient') : D.view ? place(D.view) : Infinity;
  for (const [id, n] of Object.entries(ui.nodes)) {
    const at = place(id);
    let state = D.states[id] || 'reused';
    if (id === 'photos') state = 'reused';
    else if (HEAVY.includes(id)) state = heavy.filters.length && heavy.filters.every((f) => f[id]) ? 'reused' : 'todo';
    else if (isOff(id)) state = 'off';
    n.el.dataset.state = state;
    n.el.classList.toggle('on', D.node === id);
    n.el.classList.toggle('later', at > viewAt);
    n.value.textContent = state === 'off' ? t('value.off') : keyValue(id);
    n.state.title = t(`state.${state}`);
    n.main.setAttribute('aria-label', `${t(`node.${id}`)}, ${n.value.textContent}, ${t(`state.${state}`)}`);
    n.main.setAttribute('aria-pressed', String(D.node === id));
    n.eye?.setAttribute('aria-pressed', String(seen() === id));
    n.skip?.setAttribute('aria-checked', String(!isOff(id)));
  }
  ui.undo.disabled = !R.undo.length;
  ui.redo.disabled = !R.redo.length;
  const fresh = Object.values(D.states).filter((s) => s === 'fresh').length;
  ui.legend.replaceChildren(
    h('span.key.fresh', t('state.fresh')), h('span.key.reused', t('state.reused')),
    h('span.muted', D.ms === null ? '' : fresh ? tn('develop.computed', fresh, { ms: D.ms }) : t('develop.allcached')));
  drawNote();
  drawStale();
  for (const [name, set] of Object.entries(ui.controls)) set(R.value[name]);
  if (ui.skipped) ui.skipped.hidden = !isOff(D.node);
  ui.styles.hidden = cropping();
  ui.crop.sync();
  overlays();
  for (const chip of ui.styles.querySelectorAll('.chip')) {
    chip.setAttribute('aria-pressed', String(Object.entries(S.project.styles[chip.dataset.style]).every(([k, v]) => R.value[k] === v)));
  }
  ui.zones.panel.hidden = !circling();
  if (ui.doubt) ui.doubt.hidden = !doubtful();
  if (ui.glow) {
    ui.glow.hidden = !hasGlow();
    ui.glow.querySelector('.switch').setAttribute('aria-checked', String(glowing()));
  }
  overlays();
  cancelAnimationFrame(frame);
  frame = requestAnimationFrame(wires);
}

function drawStale() {
  const running = jobRunning('build');
  const { heavy } = S.project;
  ui.stale.hidden = heavy.ready && !running;
  if (running) {
    if (!ui.bar) {
      ui.bar = progress(0, t('job.build'));
      ui.barText = h('span');
      ui.stale.replaceChildren(ui.barText, ui.bar, button(t('common.cancel'), cancelJob, { class: 'small' }));
    }
    ui.bar.set(S.job.progress);
    ui.barText.textContent = stepText(S.job.step);
    return;
  }
  ui.bar = null;
  const why = heavy.error ? errorText(heavy.error)
    : t(!heavy.filters.length || !heavy.filters.every((f) => f.stack) ? 'stale.photos'
      : heavy.filters.every((f) => f.optics) ? 'stale.stars' : 'stale.optics');
  if (ui.stale.hidden) ui.stale.replaceChildren();
  else if (ui.stale.children[1]?.textContent !== why) {
    ui.stale.replaceChildren(icon('warn', 18), h('span', why),
      heavy.error ? button(t('stack.gosort'), () => go('sort'), { class: 'small' })
        : button(t('stack.update'), async () => { await flush(); build(); }, { class: 'small accent' }));
  }
}

/** Fils entre les étapes : la nébuleuse en haut, les étoiles en bas, réunies à la fin. */
function wires() {
  if (!root || !ui.wires?.isConnected) return;
  const base = ui.graph.getBoundingClientRect();
  const at = (el, side, dy = 0.5) => {
    const b = el.getBoundingClientRect();
    return [(side === 'r' ? b.right : b.left) - base.left, b.top + b.height * dy - base.top];
  };
  const out = [];
  const wire = (a, b, cls) => {
    const c = Math.max(6, Math.min(60, (b[0] - a[0]) / 2));
    out.push(svg('path', { d: `M${a[0]} ${a[1]}C${a[0] + c} ${a[1]} ${b[0] - c} ${b[1]} ${b[0]} ${b[1]}`, class: cls }));
  };
  const ids = Object.keys(ui.nodes).filter((id) => id !== SPLIT);
  const el = (id) => ui.nodes[id].el;
  const tone = (id) => el(id).dataset.state;
  ids.slice(1).forEach((id, i) => wire(at(el(ids[i]), 'r', ids[i] === 'starless' ? 0.35 : 0.5), at(el(id), 'l'), tone(id)));
  wire(at(el(ids.at(-1)), 'r'), at(el(SPLIT), 'l', 0.35), tone(SPLIT));
  const pill = ui.starlane.firstChild;
  // Le fil des étoiles descend tout de suite dans son couloir, sous les cartes
  const [x0, y0] = at(el('starless'), 'r', 0.75);
  const [x1, y1] = at(el(SPLIT), 'l', 0.75);
  const [left, lane] = at(pill, 'l');
  const [right] = at(pill, 'r');
  out.push(svg('path', { d: `M${x0} ${y0}C${x0 + 10} ${y0} ${x0 + 2} ${lane} ${x0 + 18} ${lane}L${left} ${lane}`, class: 'star' }),
    svg('path', { d: `M${right} ${lane}L${x1 - 18} ${lane}C${x1 - 2} ${lane} ${x1 - 10} ${y1} ${x1} ${y1}`, class: 'star' }));
  ui.wires.setAttribute('width', ui.graph.offsetWidth);
  ui.wires.setAttribute('height', ui.graph.offsetHeight);
  ui.wires.replaceChildren(...out);
}

// --------------------------------------------------------------- réglages de l'étape

function drawStyles() {
  // Un style règle plusieurs étapes d'un coup : celles qu'il touche se remettent en marche
  const touched = (values) => S.project.steps.filter((s) => Object.keys(s.params).some((p) => p in values)).map((s) => s.id);
  ui.styles.replaceChildren(h('h2', t('develop.styles')), h('div.chips', Object.entries(S.project.styles).map(([name, values]) =>
    h('button.chip', {
      type: 'button', dataset: { style: name }, title: t(`style.${name}.help`),
      onclick: () => edit({ ...values, off: R.value.off.filter((s) => !touched(values).includes(s)) }),
    }, t(`style.${name}`)))));
}

function drawPanel() {
  const id = D.node;
  const step = stepOf(id);
  ui.controls = {};
  ui.skipped = null;
  ui.glow = null;
  ui.doubt = null;
  const body = [h('h2', t(`node.${id}`)), h('p.muted', t(`node.${id}.help`))];
  if (step?.can_skip) {
    ui.skipped = h('p.note', h('span', t('develop.skipped'), ' ', link(t('develop.turnon'), () => switchStep(id))));
    body.push(ui.skipped);
  }
  if (id === 'photos') body.push(heavyList(), button(t('develop.gosort'), () => go('sort')));
  else if (id === 'stack' || id === 'starless') body.push(heavyList(), button(t('develop.gostack2'), () => go('stack')));
  else if (id === 'optics') {
    body.push(slider('optics', [0, 100, 50]), h('p.note', icon('loupe', 18), h('span', t('develop.optics.hint'), ' ',
      link(t('develop.optics.loupe'), () => loupeAt(0.5, 0.5)))));
  }
  else if (id === 'palette') {
    const gallery = palettePanel();
    ui.controls.palette = gallery.sync;
    gallery.refresh();
    body.push(gallery.element);
  } else if (id === 'crop') {
    body.push(...ui.crop.panel, flag('autocrop'), button(t('crop.done'), () => select('light'), { class: 'accent' }));
  } else {
    const extra = [];
    for (const [name, limits] of Object.entries(step.params)) {
      if (!limits) continue; // les cercles ont leur propre panneau
      const control = name === 'gradient' ? levels(name, limits) : slider(name, limits);
      (['red', 'green', 'blue'].includes(name) ? extra : body).push(...[control].flat());
    }
    if (extra.length) body.push(details(t('develop.balance'), D.balance, (o) => { D.balance = o; }, ...extra));
  }
  ui.panel.replaceChildren(...body);
}

const heavyList = () => h('dl.facts', S.project.filters.filter((f) => f.kept).map((f) => [h('dt', filterLong(f.filter)),
  h('dd', `${tn('count.photos', f.kept)} · ${duration(f.exposure)}`)]));

/** Toucher un réglage d'une étape sautée la remet en marche. */
function change(name, value, key) {
  const step = S.project.steps.find((s) => name in s.params);
  const changes = { [name]: value };
  if (step && isOff(step.id)) changes.off = R.value.off.filter((s) => s !== step.id);
  edit(changes, key);
}

function slider(name, [min, max, standard]) {
  const id = `p-${name}`;
  const out = h('output', { for: id });
  const input = h('input', {
    type: 'range', id, min, max, step: 1, value: R.value[name], 'aria-describedby': `${id}-h`,
    oninput: (e) => change(name, Number(e.target.value), name),
    ondblclick: () => change(name, standard),
  });
  const reset = iconButton('reset', t('develop.default'), () => { change(name, standard); input.focus(); }, { class: 'reset' });
  const part = (x) => `${((x - min) / (max - min)) * 100}%`;
  ui.controls[name] = (v) => {
    if (Number(input.value) !== v) input.value = v;
    input.style.setProperty('--from', min < 0 ? part(Math.min(0, v)) : '0%');
    input.style.setProperty('--at', min < 0 ? part(Math.max(0, v)) : part(v));
    out.textContent = min < 0 && v > 0 ? `+${num(v)}` : num(v).replace('-', '−');
    reset.style.visibility = v === standard ? 'hidden' : 'visible';
  };
  return h('div.field', h('div.field-head', h('label', { for: id }, t(`param.${name}`)), reset, out), input,
    h('p.muted', { id: `${id}-h` }, t(`param.${name}.help`)));
}

function levels(name, [min, max]) {
  const box = h('div');
  ui.controls[name] = (v) => {
    if (box.dataset.v === String(v)) return;
    box.dataset.v = v;
    const had = box.contains(document.activeElement);
    const order = [0, AUTO_SKY, 1, 2, 3, CUSTOM_SKY].filter((x) => x >= min && x <= max);
    box.replaceChildren(segmented(t(`param.${name}`), order.map((x) => ({ value: x, label: t(`gradient.${x}`) })),
      v, (x) => {
        if (x === CUSTOM_SKY) protect();
        else change(name, x);
      }));
    if (had) box.querySelector('input:checked')?.focus();
  };
  return [h('div.field', h('div.field-head', h('span', t(`param.${name}`))), box, h('p.muted', t(`param.${name}.help`))), doubtNote(), glowSwitch(), ui.zones.panel];
}

/** « Sur mesure » commence avec un cercle, sur l'objet si « auto » l'a trouvé, sinon au milieu. */
function protect() {
  const zones = R.value.zones.length ? R.value.zones : [D.auto ? D.auto.slice(1) : ui.zones.fresh()];
  edit({ gradient: CUSTOM_SKY, zones, off: R.value.off.filter((s) => s !== 'gradient') });
}

function doubtNote() {
  ui.doubt = h('div.note', { hidden: true }, icon('warn', 18), h('div', t('develop.auto.doubt'), h('div.note-links',
    link(t('develop.auto.circle'), protect), link(t('develop.auto.gentle'), () => change('gradient', 1)))));
  return ui.doubt;
}

function glowSwitch() {
  const flip = () => {
    D.glow = !D.glow;
    sync();
    refresh();
  };
  ui.glow = h('div.field', h('div.field-head', h('span', t('develop.glow')), toggle(t('develop.glow'), false, flip)), h('p.muted', t('develop.glow.help')));
  return ui.glow;
}

function flag(name) {
  const sw = toggle(t(`param.${name}`), true, () => change(name, R.value[name] ? 0 : 1));
  ui.controls[name] = (v) => sw.setAttribute('aria-checked', String(Boolean(v)));
  return h('div.field', h('div.field-head', h('span', t(`param.${name}`)), sw), h('p.muted', t(`param.${name}.help`)));
}
