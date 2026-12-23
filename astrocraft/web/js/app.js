// Point d'entrée : en-tête, navigation entre les étapes, langue et mode nuit.
import { openSettings } from './catalogue.js';
import { get, post, attempt, errorText } from './api.js';
import { chooseLanguage, label, language, num, setLanguage, t } from './i18n.js';
import { announce, button, dialog, empty, h, icon, iconButton, primary, progress, svg, toast } from './dom.js';
import { S, cancelJob, go, listen, openProject, patchProject, pollRig, rigCommand, saveSettings, watchJob } from './state.js';
import { flush } from './recipe.js';
import * as home from './views/home.js';
import * as capture from './views/capture.js';
import * as sort from './views/sort.js';
import * as stack from './views/stack.js';
import * as develop from './views/develop.js';
import * as share from './views/share.js';
import * as archives from './views/archives.js';
import * as gallery from './views/gallery.js';

const STEPS = { capture, sort, stack, develop, share };
const ALONE = { archives, gallery }; // d'où viennent des photos : pas des étapes
const VIEWS = { ...STEPS, ...ALONE };
const main = document.getElementById('main');
const top = document.getElementById('top');
let current = null; // vue affichée
let step = 'home';
let visit = 0;

// --------------------------------------------------------------- navigation

async function route() {
  if (S.closed) return;
  const mine = ++visit;
  const [, scope, a, b] = location.hash.split('/');
  const wanted = scope === 'p' ? b : scope === 's' ? a : 'home';
  const id = scope === 'p' ? decodeURIComponent(a || '') : null;
  current?.leave?.();
  current = null;
  step = VIEWS[wanted] ? wanted : 'home';
  document.querySelectorAll('.toast.error').forEach((el) => el.remove());
  if (id) {
    try {
      await flush();
      await openProject(id);
    } catch (e) {
      if (mine !== visit) return;
      toast(errorText(e), { error: true });
      location.replace('#/');
      return;
    }
  } else {
    S.project = null;
    S.frames = null;
  }
  if (mine !== visit) return;
  show();
  main.focus({ preventScroll: true });
}

function show() {
  current?.leave?.();
  current = null;
  drawHeader();
  main.className = `view-${step}`;
  main.replaceChildren();
  main.scrollTop = 0;
  document.title = [step === 'home' ? null : t(`nav.${step}`), S.project?.name, 'AstroCraft']
    .filter(Boolean).join(' · ');
  if (step === 'home') current = home;
  else if (step !== 'capture' && !ALONE[step] && !S.project) {
    main.append(empty(t(`nav.${step}`), t('empty.project'), primary(t('empty.project.go'), () => go('home'))));
    return;
  } else current = VIEWS[step];
  current.render(main);
}

// --------------------------------------------------------------- en-tête

function stepDone(name) {
  const p = S.project;
  if (!p) return false;
  return { capture: p.counts.light > 0, sort: p.counts.kept > 0 && p.built.length > 0, stack: p.heavy.ready }[name] || false;
}

const parts = {};
function drawHeader() {
  const inProject = S.project && step !== 'home';
  parts.job = h('div.job-chip', { hidden: true });
  parts.stop = h('button.btn.stop', {
    type: 'button', title: t('rig.stop.help'), hidden: !S.rig?.connected,
    onclick: async () => { capture.stay(); if (await rigCommand('stop')) toast(t('rig.stopped')); },
  }, icon('stop', 18), t('rig.stop'));
  parts.steps = h('ol');
  top.replaceChildren(
    h('a.brand', { href: '#/', 'aria-label': t('nav.home'), title: t('nav.home') },
      svg('svg', { viewBox: '0 0 32 32', width: 26, height: 26, 'aria-hidden': 'true' },
        svg('circle', { cx: 16, cy: 16, r: 11, class: 'ring' }),
        svg('circle', { cx: 20, cy: 12, r: 3, class: 'dot' })),
      h('span', 'AstroCraft')),
    inProject ? h('label.project-name', { title: t('project.rename') },
      h('span.sr', t('project.name')),
      h('input', {
        value: S.project.name, maxlength: 80, spellcheck: 'false',
        onkeydown: (e) => { if (e.key === 'Enter') e.target.blur(); },
        onchange: (e) => {
          const name = e.target.value.trim();
          if (name) attempt(() => patchProject({ name }));
          else e.target.value = S.project.name;
        },
      }), icon('pencil', 14)) : h('div.project-name'),
    h('nav', { 'aria-label': t('nav.steps') }, parts.steps),
    h('div.top-end', parts.job, parts.stop,
      iconButton('moon', t('night.toggle'), () => {
        setNight(!S.settings.night);
        saveSettings({ night: !S.settings.night }).then(drawHeader);
      }, { 'aria-pressed': String(Boolean(S.settings.night)) }),
      iconButton('gear', t('settings.title'), openSettings),
      h('label.lang', h('span.sr', t('settings.language')), h('select', {
        value: language(),
        onchange: async (e) => {
          await setLanguage(e.target.value);
          saveSettings({ language: language() });
          show();
          top.querySelector('.lang select').focus();
        },
      }, S.info.locales.map((l) => h('option', { value: l.code }, l.name)))),
      S.info.quit ? iconButton('power', t('quit'), askQuit) : null),
  );
  drawSteps();
  drawJob();
}

// --------------------------------------------------------------- quitter

function askQuit() {
  const lost = S.rig?.session?.state === 'running' ? 'session' : S.job?.state === 'running' ? 'job' : null;
  if (!lost && !S.info.auto_quit) { quit(); return; }
  const auto = S.info.auto_quit && h('label.check',
    h('input', { type: 'checkbox', checked: S.settings.auto_quit, onchange: (e) => saveSettings({ auto_quit: e.target.checked }) }),
    h('span', h('span', t('quit.auto')), h('small.muted', t('quit.auto.help'))));
  const box = dialog(t('quit.ask'), [
    h('div.quit-body', lost && h('p', label('quit', lost)), auto),
    h('div.dialog-foot', button(t('common.cancel'), () => box.close()),
      primary(t('quit'), () => { box.close(); quit(); }))]);
}

// Tant que cette connexion est ouverte, AstroCraft sait qu'on le regarde ; sans page, il se ferme
// de lui-même. Un seul onglet la tient : un navigateur limite le nombre de connexions par site.
let presence = null;
function stay() {
  const open = () => { if (!S.closed) presence = new EventSource('api/presence'); };
  if (navigator.locks) navigator.locks.request('presence', () => { open(); return new Promise(() => {}); });
  else open();
}
window.addEventListener('pageshow', (e) => { if (e.persisted) location.reload(); });

async function quit() {
  await attempt(flush);
  if (!await attempt(() => post('quit'))) return;
  S.closed = true;
  presence?.close();
  current?.leave?.();
  current = null;
  top.replaceChildren();
  document.title = 'AstroCraft';
  main.className = '';
  main.replaceChildren(empty(t('quit.done'), t('quit.done.help')));
}

function drawSteps() {
  parts.steps.replaceChildren(...Object.keys(STEPS).map((name, i) => h('li', h('a', {
    href: S.project ? `#/p/${encodeURIComponent(S.project.id)}/${name}` : `#/s/${name}`,
    'aria-current': name === step ? 'step' : null, class: stepDone(name) ? 'done' : '',
  }, h('span.n', stepDone(name) ? icon('check', 13) : num(i + 1)), h('span', t(`nav.${name}`))))));
}

function drawJob() {
  const running = S.job?.state === 'running';
  const mine = S.job?.project === S.project?.id
    && { scan: 'sort', archives: 'sort', gallery: 'sort', build: ['stack', 'develop'], export: 'share' }[S.job?.kind]?.includes(step);
  parts.job.hidden = !running || mine;
  if (parts.job.hidden) return;
  const text = t(`job.${S.job.kind}`);
  if (!parts.job.bar) {
    parts.job.bar = progress(S.job.progress, text);
    parts.job.append(h('span', text), parts.job.bar, iconButton('close', t('common.cancel'), cancelJob));
  }
  parts.job.bar.set(S.job.progress);
}

function setNight(on) {
  document.documentElement.classList.toggle('night', Boolean(on));
}

// Filtre du mode nuit : la luminosité de l'image passe dans le seul canal rouge, assombrie.
document.body.append(svg('svg', { width: 0, height: 0, class: 'sr', 'aria-hidden': 'true' },
  svg('filter', { id: 'night', 'color-interpolation-filters': 'sRGB' }, svg('feColorMatrix', {
    type: 'matrix', values: '.26 .52 .12 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0',
  }))));

// --------------------------------------------------------------- événements

listen((what, data) => {
  if (what === 'project' && parts.steps) {
    drawSteps();
    const name = top.querySelector('.project-name input');
    if (name && S.project && document.activeElement !== name) name.value = S.project.name;
  }
  if (what === 'job' || what === 'jobdone') {
    drawJob();
    if (S.job?.state === 'running') announce(label('job', S.job.kind));
  }
  if (what === 'jobdone' && data) {
    if (data.state === 'done') announce(t('job.done'));
    if (data.state === 'done' && data.kind === 'catalogue') toast(t('catalogue.done'));
    if (data.state === 'error') toast(errorText(data.error), { error: true });
    if (data.state === 'cancelled') toast(t({ archives: 'archive.cancelled', gallery: 'gallery.cancelled', catalogue: 'catalogue.cancelled' }[data.kind] || 'job.cancelled'));
  }
  if (what === 'rig') {
    parts.stop.hidden = !S.rig?.connected;
    if (S.rig?.error && JSON.stringify(S.rig.error) !== JSON.stringify(data?.error)) toast(errorText(S.rig.error), { error: true });
    capture.watchSession(data, step === 'capture');
  }
  current?.update?.(what, data);
});

window.addEventListener('hashchange', route);
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => {
  // Déposer une recette ou une image AstroCraft n'importe où l'ouvre
  e.preventDefault();
  if (e.dataTransfer?.files.length === 1) home.openRecipe(e.dataTransfer.files[0]);
});

async function start() {
  try {
    [S.info, S.settings] = await Promise.all([get('info'), get('settings')]);
    await setLanguage(chooseLanguage(S.settings.language, S.info.locales.map((l) => l.code)));
  } catch (e) {
    // Serveur injoignable : on affiche au moins une phrase dans la langue du navigateur
    await setLanguage(chooseLanguage(null, ['fr', 'en']));
    main.append(empty('AstroCraft', errorText(e), primary(t('common.retry'), () => location.reload())));
    return;
  }
  setNight(S.settings.night);
  stay();
  await route();
  pollRig();
  watchJob();
}
start();
