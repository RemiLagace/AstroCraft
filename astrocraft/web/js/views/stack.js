// Empiler : ce qui sera calculé, ce qui est déjà prêt, et l'avancement en mots simples.
import { attempt, errorText, post } from '../api.js';
import { duration, filterLong, list, percent, t, tn } from '../i18n.js';
import { announce, button, details, empty, h, icon, primary, progress, segmented } from '../dom.js';
import { S, cancelJob, go, jobRunning, loadFrames, patchProject, projectPath, setProject, startJob } from '../state.js';
import { R, edit, loadRecipe } from '../recipe.js';
import { pixelsPanel } from '../pixels.js';
import { trailsPanel } from '../trails.js';
import { cloudsPanel } from '../clouds.js';

let root = null;
let running = null;
let advanced = false;
let started = 0;

export function render(el) {
  root = el;
  loadRecipe();
  draw();
}
export const leave = () => { root = null; running = null; };

export function update(what) {
  if (!root) return;
  if (what === 'job' && running) return tell();
  if (what === 'job' || what === 'jobdone') return draw();
  if (what === 'project' && !running && !root.contains(document.activeElement)) return draw();
  if (what === 'project' && !running) return refresh();
  return undefined;
}

export const build = () => { started = Date.now(); return startJob(() => post(projectPath('/build'))); };
export const stepText = (s) => t(`step.${s.code}`, { ...s.params, ...(s.params?.filter && { filter: filterLong(s.params.filter) }) });

function draw() {
  const p = S.project;
  running = null;
  root.replaceChildren();
  if (!p.counts.light) {
    root.append(empty(t('stack.title'), t('stack.nophotos'), primary(t('stack.nophotos.go'), () => go('sort'))));
    return;
  }
  const head = h('div.bar');
  const table = h('div.lanes');
  const extra = h('div.stack-extra');
  root.append(h('div.narrow', head, table, extra));
  ui = { head, table, extra };
  if (jobRunning('build')) {
    running = { bar: progress(0, t('job.build')), text: h('p.step-text'), time: h('span.muted') };
    head.append(h('div', h('h1', t('stack.running')), h('p.muted', t('stack.running.help'))));
    extra.append(h('div.running', running.text, running.bar,
      h('div.running-foot', running.time, button(t('common.cancel'), cancelJob))));
    lanes();
    tell();
    return;
  }
  refresh();
  ui.result = [result(), calibration(), coverage()];
  extra.append(...[...ui.result, problem(), unsolved(), !p.heavy.error && trailsPanel(), !p.heavy.error && cloudsPanel(), !p.heavy.error && pixelsPanel(), details(t('common.advanced'), advanced, (o) => { advanced = o; }, settings())].filter(Boolean));
}
let ui = {};

function refresh() {
  const { heavy, built } = S.project;
  const go_ = heavy.ready
    ? primary([t('stack.next'), icon('right', 18)], () => go('develop'))
    : primary(built.length ? t('stack.update') : t('stack.start'), build, { disabled: Boolean(heavy.error) });
  ui.head.replaceChildren(h('div', h('h1', heavy.ready ? t('stack.ready') : t('stack.title')),
    h('p.muted', heavy.ready ? t('stack.ready.help') : t('stack.help'))), go_);
  for (const el of ui.result || []) if (el) el.hidden = !heavy.ready;
  lanes();
}

/** Un filtre par ligne, trois voyants : pile, netteté, étoiles. */
function lanes() {
  const p = S.project;
  const light = (on, key) => h('span.lamp', { class: on ? 'on' : '' }, h('i'),
    h('span', t(`lamp.${key}`)), h('small', on ? t('lamp.reused') : t('lamp.todo')));
  const step = jobRunning('build') ? S.job.step : null;
  ui.table.replaceChildren(...p.heavy.filters.map((f) => {
    const info = p.filters.find((x) => x.filter === f.filter);
    return h('div.lane', { class: step?.params?.filter === f.filter ? 'active' : '' },
      h('div.lane-name', h('strong', filterLong(f.filter)),
        h('span.muted', `${tn('count.photos', f.count)} · ${duration(info?.exposure)}`)),
      corrected(f), h('i.wire'), light(f.stack, 'stack'), h('i.wire'), light(f.optics, 'optics'), h('i.wire'), light(f.starless, 'starless'));
  }));
  const notes = [...new Set(p.heavy.filters.flatMap((f) => f.calibration.notes))];
  ui.table.append(...notes.map((n) => h('p.note', icon('warn', 18), t(`calibration.note.${n}`))));
  const skipped = Object.keys(p.heavy.skipped || {});
  if (skipped.length) ui.table.append(h('p.note', icon('warn', 18), t('stack.skipped', { filters: skipped })));
}

/** Première étape de la chaîne : darks, flats et bias, choisis automatiquement. */
function corrected(f) {
  const c = f.calibration;
  const used = ['dark', 'flat', 'bias'].filter((k) => c[k]).map((k) => tn(`count.${k}`, c[k]));
  return h('span.lamp', { class: c.state !== 'none' ? 'on' : '', title: t(`calibration.${c.state}.help`) }, h('i'),
    h('span', t('lamp.calibration')), h('small', c.state === 'auto' ? list(used) : t(`calibration.${c.state}`)));
}

let lastFilter = null;
function tell() {
  running.bar.set(S.job.progress);
  const text = stepText(S.job.step);
  if (running.text.textContent !== text) {
    running.text.textContent = text;
    announce(text);
  }
  if (started) running.time.textContent = t('stack.elapsed', { time: duration((Date.now() - started) / 1000) });
  const filter = S.job.step.params?.filter;
  if (filter !== lastFilter) { lastFilter = filter; lanes(); }
}

function result() {
  const r = S.lastBuild[S.project.id];
  if (!r || !S.project.heavy.ready) return null;
  return h('section.panel.result', h('p', h('strong', tn('result.built', r.built.length, { time: duration(r.seconds) }))),
    r.reused.length > 0 && h('p.muted', t('result.reused', { filters: r.reused })),
    r.lost.length > 0 && h('p', icon('warn', 17), ' ', tn('result.lost', r.lost.length)),
    r.lost.length > 0 && h('ul.names', r.lost.map((n) => h('li', n))));
}

/** Le ciel n'a pas été reconnu : les étoiles sont parties d'après leur forme. */
function unsolved() {
  const { built, heavy } = S.project;
  return heavy.ready && built.some((b) => b.stars === 'unsolved') && h('p.note', icon('warn', 18), t('catalogue.unsolved'));
}

/** Une photo avant et après la correction. */
function calibration() {
  const { heavy } = S.project;
  const done = heavy.filters.filter((f) => f.calibration.state === 'auto');
  if (!done.length || !heavy.ready) return null;
  const pairs = h('div.pairs');
  const fill = (open) => {
    if (!open || pairs.firstChild) return;
    pairs.append(...done.map((f) => h('figure',
      h('img', { src: `api/${projectPath(`/calibration/${encodeURIComponent(f.filter)}`)}?v=${Date.now()}`, alt: t('calibration.alt', { filter: filterLong(f.filter) }) }),
      h('figcaption', h('strong', filterLong(f.filter))))));
  };
  return h('section.panel', h('p', t('calibration.auto.help')),
    details(t('calibration.show'), false, fill, pairs, h('p.muted', t('calibration.legend'))));
}

/** Combien de photos ont servi, pixel par pixel. */
function coverage() {
  const { built, heavy } = S.project;
  if (!built.length || !heavy.ready || built.some((b) => b.coverage == null)) return null;
  const maps = h('div.maps');
  const fill = (open) => {
    if (!open || maps.firstChild) return;
    maps.append(...built.map((b) => h('figure',
      h('img', { src: `api/${projectPath(`/coverage/${encodeURIComponent(b.filter)}`)}?v=${Date.now()}`, alt: t('coverage.alt', { filter: filterLong(b.filter) }) }),
      h('figcaption', h('strong', filterLong(b.filter)), ' ', h('span.muted', t('coverage.mean', { part: percent(b.coverage) }))))));
  };
  return h('section.panel', h('p', t('coverage.help')),
    details(t('coverage.show'), false, fill, maps, h('p.muted', t('coverage.legend'))));
}

// --------------------------------------------------------------- empêchements

function problem() {
  const { error } = S.project.heavy;
  if (!error) return null;
  const box = h('section.panel.trouble', h('p', icon('warn', 20), ' ', errorText(error)));
  const actions = h('div.actions');
  box.append(actions);
  if (error.code === 'mixed_cameras' || error.code === 'mixed_sizes') choices(error.code, actions);
  else actions.append(button(t('stack.gosort'), () => go('sort')));
  return box;
}

/** Des photos de deux appareils ne s'empilent pas ensemble : on propose lesquelles garder. */
async function choices(code, actions) {
  const frames = (S.frames || await attempt(loadFrames) || []).filter((f) => f.kind === 'light' && f.keep);
  const groups = new Map();
  for (const f of frames) {
    const key = code === 'mixed_sizes' ? t('fact.size.value', { w: f.width, h: f.height })
      : f.filter === 'RGB' ? t('stack.colour') : t('stack.mono');
    groups.set(key, [...(groups.get(key) || []), f.id]);
  }
  actions.append(...[...groups].map(([name, ids]) => button(tn('stack.keeponly', ids.length, { name }), async () => {
    const others = frames.map((f) => f.id).filter((id) => !ids.includes(id));
    const project = await attempt(() => post(projectPath('/frames'), { ids: others, keep: false }));
    if (!project) return;
    S.frames = null;
    setProject(project);
    if (root) draw();
  })));
}

// --------------------------------------------------------------- réglages avancés

function settings() {
  const p = S.project;
  const out = h('output', opticsText(R.value.optics));
  return [
    h('div.field', h('h3', t('rejection.title')), h('p.muted', t('rejection.help')),
      segmented(t('rejection.title'), ['soft', 'normal', 'strong'].map((v) => ({ value: v, label: t(`rejection.${v}`) })),
        p.rejection, (rejection) => attempt(() => patchProject({ rejection })))),
    h('div.field', h('label', { for: 'optics' }, h('h3', t('param.optics')), out), h('p.muted', t('param.optics.help')),
      h('input', {
        type: 'range', id: 'optics', min: 0, max: 100, value: R.value.optics,
        oninput: (e) => { out.textContent = opticsText(+e.target.value); },
        onchange: (e) => edit({ optics: +e.target.value }, 'optics'),
        ondblclick: (e) => { e.target.value = 50; out.textContent = opticsText(50); edit({ optics: 50 }); },
      })),
  ];
}
export const opticsText = (v) => (v ? t('unit.percent', { n: Math.round(v) }) : t('value.none'));
