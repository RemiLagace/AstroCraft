// Capturer : brancher, choisir une cible, pointer, faire la mise au point, photographier.
import { attempt, errorText, get, post } from '../api.js';
import { clock, duration, exposure, filterLong, label, language, list, num, t, tn } from '../i18n.js';
import { announce, button, details, h, icon, link, primary, progress, segmented, toast } from '../dom.js';
import { S, createProject, go, pollRig, rigCommand, saveSettings, startJob } from '../state.js';
import { CITIES } from '../cities.js';

// Tout ce que l'utilisateur a choisi : survit au changement de langue et d'écran
const C = {
  stage: null, targets: null, loaded: 0, target: null, search: '', hidden: false, sizes: [], sizedShot: null,
  shotExposure: 5, shotFilter: null, retake: true, minutes: null, kind: null, plan: null, waiting: null, tested: false, busy: false, stay: false,
};
const PRESETS = [30, 60, 120, 240];

let root = null;
let ui = {};
let shape = '';

export function render(el) {
  root = el;
  draw();
}
export const leave = () => { root = null; };

export function update(what) {
  if (!root || what !== 'rig') return;
  // On ne redessine tout que si l'écran change de nature ; sinon on rafraîchit les valeurs
  if (shapeNow() !== shape) draw();
  else live();
}

const stage = () => C.stage || 'target';
const ended = () => S.rig?.session && S.rig.session.state !== 'running' && C.stage === 'ended';
const noPlace = () => S.settings.latitude == null || S.settings.longitude == null;
const shapeNow = () => [S.rig?.connected, S.rig?.session?.state === 'running', ended(), noPlace()].join();

function draw() {
  // Page rouverte après la fin d'une séance dont les photos n'ont pas encore été triées
  if (!C.stage && S.rig?.session && S.rig.session.state !== 'running' && localStorage.getItem('session')) C.stage = 'ended';
  shape = shapeNow();
  ui = {};
  root.replaceChildren();
  if (!S.rig?.connected) { connect(); return; }
  ui.view = h('div.scope-view');
  ui.status = h('div.rig-status');
  ui.side = h('div.guide');
  root.append(h('div.capture', h('div.scope', ui.view, ui.status, rigDetails()), ui.side));
  if (S.rig.session?.state === 'running') sessionPanel();
  else if (ended()) endedPanel();
  else if (noPlace()) placePanel();
  else {
    if (C.stage === 'ended') C.stage = null;
    stages();
  }
  live();
}

// --------------------------------------------------------------- branchement

const DRIVERS = {
  alpaca: { port: 32323, saved: () => JSON.parse(localStorage.getItem('alpaca') || '{}'), save: (host, port) => localStorage.setItem('alpaca', JSON.stringify({ host, port })) },
  indi: { port: 7624, saved: () => ({ host: S.settings.indi_host, port: S.settings.indi_port }), save: (host, port) => saveSettings({ indi_host: host, indi_port: port }) },
};

async function connectTo(body, el) {
  el.disabled = true;
  await rigCommand('connect', body);
  el.disabled = false;
}

function connect() {
  const driver = localStorage.getItem('driver') === 'indi' ? 'indi' : 'alpaca';
  const choose = (value) => { localStorage.setItem('driver', value); if (root) draw(); };
  root.append(h('div.empty.connect',
    icon('telescope', 44),
    h('h1', t('connect.title')),
    segmented(t('connect.kind'), ['alpaca', 'indi'].map((v) => ({ value: v, label: t(`connect.${v}`) })), driver, choose),
    h('p', t(`connect.${driver}.help`)),
    driver === 'alpaca' ? smartPanel() : [addressForm('indi'),
      details(t('connect.what'), false, null, h('p', t('connect.what.text')))],
    driver === 'alpaca' && button([icon('download'), t('home.gallery')], () => go('gallery')),
    h('p.or', t('connect.or')),
    button([icon('simulator'), t('connect.simulator')], (e) => connectTo({ driver: 'simulator' }, e.currentTarget))));
}

function addressForm(driver) {
  const { port: usual, saved, save } = DRIVERS[driver];
  const known = saved();
  const host = h('input', { value: known.host || (driver === 'indi' ? 'localhost' : ''), required: true, spellcheck: 'false' });
  const port = h('input', { type: 'number', min: 1, max: 65535, value: known.port || usual, required: true });
  const submit = h('button.btn', { type: 'submit', class: driver === 'indi' ? 'primary' : '' }, t('connect.go'));
  return h('form', {
    onsubmit: (e) => {
      e.preventDefault();
      const body = { driver, host: host.value.trim(), port: Number(port.value) };
      save(body.host, body.port);
      connectTo(body, submit);
    },
  }, h('div.fields', h('label', t('connect.host'), host), h('label', t('connect.port'), port)), submit);
}

/** Télescopes intelligents : on les cherche sur le réseau, l'adresse à la main reste en secours. */
function smartPanel() {
  const found = h('div.found', { 'aria-live': 'polite' });
  const manual = details(t('connect.manual'), Boolean(DRIVERS.alpaca.saved().host), null, addressForm('alpaca'));
  const show = (list) => {
    manual.open = !list.length;
    found.replaceChildren(list.length ? h('ul', list.map((x) => h('li', h('button', {
      type: 'button',
      onclick: (e) => {
        DRIVERS.alpaca.save(x.host, x.port);
        connectTo({ driver: 'alpaca', host: x.host, port: x.port }, e.currentTarget);
      },
    }, h('strong', x.name || x.host), h('span.muted', `${x.host}:${x.port}`))))) : h('p.muted', t('connect.nothing')));
  };
  const search = primary(t('connect.search'), async () => {
    search.disabled = true;
    search.textContent = t('connect.searching');
    found.replaceChildren();
    const list = await attempt(() => get('rig/discover'));
    search.disabled = false;
    search.textContent = t('connect.search');
    if (list) show(list);
  });
  return [search, found, manual];
}

function placePanel() {
  const lat = h('input', { type: 'number', step: 'any', min: -90, max: 90 });
  const lon = h('input', { type: 'number', step: 'any', min: -180, max: 180 });
  const city = h('select', {
    onchange: () => { const c = CITIES.find((x) => x[0] === city.value); if (c) [, lat.value, lon.value] = c; },
  }, h('option', { value: '' }, t('location.choose')), CITIES.map((c) => h('option', { value: c[0] }, c[0])));
  ui.side.append(h('form.stage.open', {
    novalidate: true,
    onsubmit: async (e) => {
      e.preventDefault();
      if (!lat.value || !lon.value || !lat.checkValidity() || !lon.checkValidity()) {
        toast(t('location.missing'), { error: true });
        return;
      }
      await saveSettings({ latitude: Number(lat.value), longitude: Number(lon.value) });
      C.targets = null;
      if (root) draw();
    },
  }, h('div.stage-body', h('h1', t('location.title')), h('p.muted', t('location.help')),
    h('label', t('location.city'), city),
    details(t('location.exact'), false, null,
      h('div.fields', h('label', t('location.latitude'), lat), h('label', t('location.longitude'), lon)),
      h('p.muted', t('location.exact.help'))),
    h('button.btn.primary', { type: 'submit' }, t('common.continue')))));
}

// --------------------------------------------------------------- les trois temps

function stages() {
  const now = stage();
  const all = { target: targetStage, focus: focusStage, shoot: shootStage };
  const done = { target: C.target && targetName(C.target), focus: C.sizes.length ? t('focus.size', { n: C.sizes.at(-1) }) : null };
  ui.side.replaceChildren(...Object.keys(all).map((name, i) => {
    const open = name === now;
    return h('section.stage', { class: open ? 'open' : '' },
      h('h2', h('button', {
        type: 'button', 'aria-expanded': String(open), disabled: name !== 'target' && !C.target, onclick: () => next(name),
      }, h('span.n', num(i + 1)), h('span', t(`stage.${name}`)), !open && done[name] && h('span.muted', done[name]))),
      open && all[name]());
  }));
}
function next(name) {
  C.stage = name;
  if (root) draw();
}

const targetName = (x) => x.name?.[language()] || x.name?.en || x.name?.fr || x.id;

async function loadTargets() {
  C.loaded = Date.now();
  const targets = await attempt(() => get('targets?at=now'));
  if (!targets) return;
  C.targets = targets;
  if (C.target) C.target = targets.find((x) => x.id === C.target.id) || C.target;
  if (root && ui.targets) fillTargets();
}

function targetStage() {
  if (!C.targets || Date.now() - C.loaded > 300000) loadTargets();
  ui.targets = h('ul.targets');
  ui.point = primary('', point);
  const box = h('div.stage-body',
    h('p.muted', t('target.help')),
    h('input', {
      type: 'search', placeholder: t('target.search'), 'aria-label': t('target.search'), value: C.search,
      oninput: (e) => { C.search = e.target.value; fillTargets(); },
    }), ui.targets, ui.point);
  fillTargets();
  return box;
}

function fillTargets() {
  const plain = (s) => s.normalize('NFD').replace(/\p{M}/gu, '').replace(/œ/gi, 'oe').toLowerCase().replace(/\s/g, '');
  const query = plain(C.search);
  const found = (C.targets || []).filter((x) => !query || plain(`${x.id} ${x.name?.fr} ${x.name?.en}`).includes(query));
  const up = found.filter((x) => x.visible !== false); // null : lieu inconnu, on ne cache rien
  const down = found.filter((x) => x.visible === false);
  const pick = (x, el) => {
    if (C.target?.id !== x.id) Object.assign(C, { plan: null, kind: null, sizes: [], tested: false });
    C.target = x;
    ui.targets.querySelectorAll('[aria-pressed="true"]').forEach((b) => b.setAttribute('aria-pressed', 'false'));
    el.setAttribute('aria-pressed', 'true');
    pointLabel();
  };
  const row = (x) => h('li', h('button', {
    type: 'button', 'aria-pressed': String(C.target?.id === x.id), onclick: (e) => pick(x, e.currentTarget),
  },
  h('span.t-name', h('strong', targetName(x)), h('span.muted', `${label('kind', x.kind)} · ${t(`difficulty.${x.difficulty}`)}`)),
  h('span.t-sky', x.altitude != null && h('span', x.altitude > 0 ? t('target.altitude', { alt: num(x.altitude) }) : t('target.below')),
    x.best && h('span.muted', t('target.best', { time: x.best, alt: num(x.best_altitude) })))));
  ui.targets.replaceChildren(...up.map(row));
  if (C.targets && !up.length) ui.targets.append(h('li.muted.none', t('target.none')));
  if (down.length) {
    ui.targets.append(h('li', details(tn('target.hidden', down.length), C.hidden || (Boolean(query) && !up.length),
      (o) => { if (!query) C.hidden = o; }, h('ul', down.map(row)))));
  }
  pointLabel();
}
function pointLabel() {
  ui.point.disabled = !C.target || C.busy;
  ui.point.textContent = C.target ? t('target.point', { name: targetName(C.target) }) : t('target.pick');
}

/** Attend la fin du geste en cours (déplacement, moteur de mise au point…). */
async function rigIdle() {
  for (let i = 0; i < 120 && (S.rig?.activity || S.rig?.focuser?.moving); i++) {
    await new Promise((r) => setTimeout(r, 500));
    await pollRig();
  }
}

async function point() {
  C.busy = true;
  pointLabel();
  if (S.rig.mount?.parked && await rigCommand('unpark')) await rigIdle();
  const ok = await rigCommand('goto', { target: C.target.id });
  C.busy = false;
  if (ok) next('focus');
  else if (root && ui.point) pointLabel();
}

// --------------------------------------------------------------- mise au point

function focusStage() {
  ui.focusHelp = h('p');
  ui.sizes = h('div.sizes', { 'aria-live': 'polite' });
  const filters = S.rig.filters || [];
  ui.shoot = h('button.btn', { type: 'button', onclick: shot });
  ui.sharp = h('button.btn', { type: 'button', onclick: () => next('shoot') }, t('focus.done'));
  ui.focuser = S.rig.focuser && h('div.focuser', h('h3', t('focus.move')), h('p.muted', t('focus.move.help')),
    h('div.focus-buttons', [-100, -10, 10, 100].map((n) =>
      button(`${n > 0 ? '+' : '−'}${num(Math.abs(n))}`, () => move(n), { 'aria-label': t('focus.step', { n: num(n) }) }))),
    h('label.check', h('input', { type: 'checkbox', checked: C.retake, onchange: (e) => { C.retake = e.target.checked; } }), t('focus.retake')));
  return h('div.stage-body', ui.focusHelp, ui.sizes, h('div.actions', ui.shoot, ui.sharp), ui.focuser,
    details(t('common.advanced'), false, null, h('div.fields',
      h('label', t('shot.exposure'), h('select', { value: C.shotExposure, onchange: (e) => { C.shotExposure = Number(e.target.value); } },
        [1, 2, 5, 10, 30].map((s) => h('option', { value: s }, exposure(s))))),
      filters.length > 0 && h('label', t('shot.filter'), h('select', {
        value: C.shotFilter || S.rig.filter || filters[0], onchange: (e) => { C.shotFilter = e.target.value; },
      }, filters.map((f) => h('option', { value: f }, filterLong(f))))))));
}

async function shot() {
  C.waiting = { since: Date.now() };
  live();
  const ok = await rigCommand('shot', { exposure: C.shotExposure, ...(C.shotFilter && { filter: C.shotFilter }) });
  if (!ok) C.waiting = null;
  else if (C.waiting) C.waiting.started = true;
  live();
}
async function move(steps) {
  if (!await rigCommand('focus', { steps }) || !C.retake) return;
  // La photo de contrôle attend que le moteur ait fini
  await rigIdle();
  if (root && stage() === 'focus') shot();
}

/** Mesure du dernier cliché : `rig.last` pour une photo d'essai, sinon celle de la séance. */
const lastMeasure = () => S.rig?.last || S.rig?.session?.last;

function noteShot() {
  const n = S.rig.shot;
  if (!n || n === C.sizedShot) return;
  C.sizedShot = n;
  if (!C.waiting) return; // image d'une séance, pas une photo d'essai
  C.waiting = null;
  C.tested = true;
  const size = lastMeasure()?.hfd;
  if (size) C.sizes = [...C.sizes, size].slice(-6);
}

// --------------------------------------------------------------- plan de la séance

const NARROW = ['Ha', 'OIII', 'SII'];
const BROAD = ['L', 'R', 'G', 'B'];
// Télescope intelligent : une caméra couleur et deux filtres, un pour chaque genre d'image
const SMART = { narrow: ['LP'], broad: ['IR'] };
const wheel = (names) => names.filter((n) => (S.rig.filters || []).includes(n));
const pick = (kind) => (wheel([...NARROW, ...BROAD]).length ? wheel(kind === 'narrow' ? NARROW : BROAD) : wheel(SMART[kind]));
const bothKinds = () => pick('narrow').length > 0 && pick('broad').length > 0;

function makePlan() {
  if (!C.kind || !bothKinds()) {
    C.kind = pick('narrow').length && (!bothKinds() || C.target?.filters === 'narrow') ? 'narrow' : 'broad';
  }
  const simulated = S.rig.driver === 'simulator';
  C.minutes ??= simulated ? 30 : 60;
  let filters = pick(C.kind);
  if (!filters.length) filters = [S.rig.filter || S.rig.filters?.[0] || null];
  // Sur une monture altazimutale, le ciel tourne dans l'image : une longue pose file dans les coins
  const seconds = S.rig.mount?.altaz ? 10 : C.kind === 'narrow' && !simulated ? 180 : 60;
  C.plan = filters.map((filter) => ({
    filter, exposure: seconds, count: Math.max(3, Math.round((C.minutes * 60) / filters.length / seconds)),
  }));
}
const planTime = () => C.plan.reduce((s, p) => s + p.count * p.exposure, 0);

function shootStage() {
  if (!C.plan) makePlan();
  const summary = h('p.plan-summary');
  const tell = () => {
    const names = C.plan.map((p) => p.filter).filter(Boolean);
    summary.textContent = [tn('plan.summary', C.plan.reduce((s, p) => s + p.count, 0), { time: duration(planTime()) }),
      names.length ? t('plan.filters', { filters: list(names) }) : '',
      S.rig.driver === 'simulator' ? t('plan.simulated') : t('plan.end', { time: clock(new Date(Date.now() + planTime() * 1000)) })].filter(Boolean).join(' ');
  };
  const cell = (row, key, max) => h('input', {
    type: 'number', min: 1, max, value: row[key], 'aria-label': `${t(`plan.${key}`)} ${row.filter || ''}`,
    onchange: (e) => { row[key] = Math.min(Math.max(1, Math.round(Number(e.target.value)) || 1), max); e.target.value = row[key]; tell(); },
  });
  const table = () => h('table.plan', h('thead', h('tr', h('th', t('plan.filter')), h('th', t('plan.count')), h('th', t('plan.exposure')))),
    h('tbody', C.plan.map((row) => h('tr', h('td', row.filter || t('plan.nofilter')), h('td', cell(row, 'count', 5000)), h('td', cell(row, 'exposure', 1800))))));
  const custom = h('div', table());
  const change = (changes) => { Object.assign(C, changes); makePlan(); custom.replaceChildren(table()); tell(); };
  tell();
  return h('div.stage-body',
    h('h3', t('plan.time')),
    segmented(t('plan.time'), PRESETS.map((m) => ({ value: m, label: duration(m * 60) })), C.minutes, (minutes) => change({ minutes })),
    h('p.muted', t('plan.time.help')),
    bothKinds() && [h('h3', t('plan.kind')), segmented(t('plan.kind'), ['narrow', 'broad'].map((v) => ({ value: v, label: t(`plan.${v}`) })), C.kind, (kind) => change({ kind })),
      h('p.muted', t('plan.kind.help'))],
    summary,
    primary(t('session.start'), startSession),
    details(t('common.advanced'), false, null, custom));
}

async function startSession(e) {
  const pressed = e.currentTarget;
  pressed.disabled = true;
  try {
    if (!S.project && !await attempt(() => createProject(targetName(C.target)))) return;
    const project = S.project.id;
    const ok = await rigCommand('session', {
      project, target: C.target.id,
      plan: C.plan.map(({ filter, ...rest }) => (filter ? { filter, ...rest } : rest)),
    });
    if (!ok) return;
    localStorage.setItem('session', project);
    go('capture', project); // l'adresse porte maintenant le projet créé
  } finally {
    pressed.disabled = false;
  }
}

// --------------------------------------------------------------- séance en cours

function sessionPanel() {
  const s = S.rig.session;
  ui.total = progress(0, t('session.running'));
  ui.left = h('p.big');
  ui.rows = h('div.session-rows', s.plan.map((p) => {
    const name = p.filter ? filterLong(p.filter) : t('plan.nofilter');
    const bar = progress(0, name);
    const text = h('span.muted');
    return Object.assign(h('div', h('span', name), text, bar), { bar, text });
  }));
  ui.side.replaceChildren(h('section.stage.open', h('div.stage-body',
    h('h1', t('session.running')), ui.left, ui.total, ui.rows, h('p.muted', t('session.help')),
    button(t('session.stop'), async (e) => {
      const b = e.currentTarget;
      b.disabled = true;
      if (await rigCommand('session/stop')) toast(t('session.stopping'));
      else b.disabled = false;
    }))));
}

function endedPanel() {
  const s = S.rig.session;
  ui.side.replaceChildren(h('section.stage.open', h('div.stage-body',
    h('h1', s.state === 'error' ? t('session.error') : t('session.ended')),
    s.error && h('p.note', icon('warn', 18), errorText(s.error)),
    h('p', tn('session.frames', s.frames)),
    s.frames > 0 && primary(t('session.sort'), collect),
    link(t('session.again'), () => next('target')))));
}

/** Relit les photos de la séance, puis passe au tri. */
async function collect() {
  const id = localStorage.getItem('session') || S.project?.id;
  if (!id) return;
  const path = `projects/${encodeURIComponent(id)}`;
  const project = S.project?.id === id ? S.project : await attempt(() => get(path));
  if (!project) return;
  const started = await startJob(() => post(`${path}/folders`, { path: `${project.path}/captures` }));
  if (!started) return;
  localStorage.removeItem('session');
  C.stage = null;
  go('sort', id);
}

/** Après un arrêt d'urgence, on reste devant le télescope. */
export const stay = () => { C.stay = true; };

/** Appelé à chaque lecture de l'état, quel que soit l'écran affiché. */
export function watchSession(before, here) {
  const now = S.rig?.session;
  if (before?.session?.state !== 'running' || !now || now.state === 'running') return;
  C.stage = 'ended';
  announce(t('session.ended'));
  const held = C.stay;
  C.stay = false;
  if (now.error) toast(errorText(now.error), { error: true });
  if (now.state === 'error' || !now.frames || held) return;
  if (here) collect();
  else toast(t('session.ended'), { action: { label: t('session.sort'), run: collect } });
}

// --------------------------------------------------------------- valeurs en direct

function rigDetails() {
  const { names, driver, mount } = S.rig;
  return details(t('rig.title'), false, null,
    h('dl.facts', ['mount', 'camera', 'wheel', 'focuser'].filter((k) => names?.[k]).map((k) => [h('dt', t(`rig.${k}`)), h('dd', names[k])])),
    ui.coords = h('p.muted'),
    h('div.actions',
      mount && button(t('rig.park'), async () => { if (await rigCommand('park')) toast(t('rig.parking')); }, { title: t('rig.park.help') }),
      mount && button(t('rig.unpark'), () => rigCommand('unpark')),
      button(t('rig.disconnect'), () => rigCommand('disconnect'))),
    driver === 'simulator' && h('p.muted', t('rig.simulated')));
}

function statusText() {
  const { mount, camera, focuser } = S.rig;
  if (mount?.slewing) return t('rig.slewing');
  if (camera?.exposing) return t('rig.exposing', { time: exposure(Math.ceil(camera.exposure_left || 0)) });
  if (focuser?.moving) return t('rig.focusing');
  if (mount?.parked) return t('rig.parked');
  return mount?.tracking ? t('rig.tracking') : t('rig.ready');
}

function live() {
  const { rig } = S;
  if (!root || !rig?.connected || !ui.view) return;
  noteShot();
  const busy = rig.activity || rig.mount?.slewing || rig.camera?.exposing || rig.focuser?.moving;
  ui.status.replaceChildren(h('span.state', { class: busy ? 'busy' : '' }, statusText()), ...[
    rig.mount?.altitude != null && t('rig.altitude', { alt: num(rig.mount.altitude) }),
    rig.filter && t('rig.filter', { filter: rig.filter }),
    rig.camera?.temperature != null && t('rig.temperature', { n: num(rig.camera.temperature) }),
    rig.session?.state === 'running' && rig.session.last?.hfd && t('focus.size', { n: rig.session.last.hfd }),
  ].filter(Boolean).map((x) => h('span.muted', x)));
  if (rig.mount) ui.coords.textContent = t('rig.coords', { ra: rig.mount.ra.toFixed(3), dec: rig.mount.dec.toFixed(3) });

  if (rig.shot) {
    const src = `api/rig/shot.jpg?n=${rig.shot}`;
    if (ui.view.dataset.src !== src) {
      ui.view.dataset.src = src;
      ui.view.replaceChildren(h('img', { src, alt: t('shot.alt') }));
    }
  } else if (!ui.view.firstChild) ui.view.append(h('div.placeholder', icon('telescope', 48), h('p', t('shot.none'))));

  if (ui.shoot) liveFocus(busy);
  if (ui.rows) liveSession(rig.session);
}

function liveFocus(busy) {
  // Un cliché qui n'arrive jamais ne doit pas bloquer le bouton
  if (C.waiting && ((C.waiting.started && S.rig.activity === null)
    || Date.now() - C.waiting.since > (C.shotExposure + 90) * 1000)) C.waiting = null;
  const any = C.tested;
  ui.shoot.disabled = Boolean(C.waiting || busy);
  ui.shoot.textContent = C.waiting ? t('shot.waiting') : any ? t('shot.again') : t('shot.take');
  ui.shoot.classList.toggle('primary', !any);
  ui.sharp.classList.toggle('primary', any);
  ui.sharp.disabled = Boolean(C.waiting);
  ui.focusHelp.textContent = S.rig.mount?.slewing ? t('focus.wait') : any ? t(C.sizes.length ? 'focus.compare' : 'focus.look') : t('focus.help');
  if (ui.focuser) ui.focuser.hidden = !any;
  const best = Math.min(...C.sizes);
  const last = C.sizes.length - 1;
  const key = C.sizes.join();
  if (ui.sizes.dataset.key === key) return;
  ui.sizes.dataset.key = key;
  ui.sizes.replaceChildren(...C.sizes.map((n, i) => h('span', { class: i === last ? 'now' : '' }, h('b', num(n, 1)),
    i === last && h('small', !last ? t('focus.unit') : n <= best ? t('focus.better') : t('focus.worse')))));
}

function liveSession(s) {
  const total = s.plan.reduce((x, p) => x + p.count * p.exposure, 0) || 1;
  ui.total.set(s.plan.reduce((x, p) => x + p.done * p.exposure, 0) / total);
  ui.left.textContent = t('session.left', { time: duration(s.remaining) });
  s.plan.forEach((p, i) => {
    const row = ui.rows.children[i];
    if (!row) return;
    row.bar.set(p.done / p.count);
    row.text.textContent = t('session.count', { done: p.done, count: p.count });
  });
}
