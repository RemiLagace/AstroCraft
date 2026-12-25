// Partager : enregistrer l'image finale, et la recette pour la refaire.
import { attempt, get, image, post } from '../api.js';
import { bytes, date, t, tn } from '../i18n.js';
import { announce, button, empty, h, icon, primary, progress } from '../dom.js';
import { S, cancelJob, go, jobRunning, projectPath, startJob } from '../state.js';
import { R, flush, loadRecipe } from '../recipe.js';
import { build, stepText } from './stack.js';
import { credits } from './sort.js';
import { screen, wallpaperTool } from '../wallpaper.js';

const FORMATS = ['share', 'screen', 'jpeg', 'png', 'tiff'];
const chosen = new Set(['share', 'jpeg']);
let root = null;
let ui = {};
let picture = null;
let size = null; // taille réelle de l'image finale
let watcher = null;
let fresh = new Set(); // fichiers du dernier export

export function render(el) {
  root = el;
  ui = {};
  const p = S.project;
  if (!p.built.length) {
    el.append(empty(t('share.title'), t('develop.notstacked'), primary(t('develop.gostack'), () => go('stack'))));
    return;
  }
  loadRecipe();
  ui.photo = h('div.share-photo');
  ui.wall = wallpaperTool(() => ui.photo?.querySelector('img'), () => size);
  ui.action = h('div.share-action');
  ui.files = h('div.files');
  el.append(h('div.share', ui.photo, h('div.share-side',
    h('h1', t('share.title')),
    h('fieldset.formats', h('legend', t('share.formats')), FORMATS.map((f) => h('label',
      h('input', { type: 'checkbox', checked: chosen.has(f), onchange: (e) => { if (e.target.checked) chosen.add(f); else chosen.delete(f); action(); wall(); } }),
      h('span', h('strong', t(`format.${f}`)), h('small', t(`format.${f}.help`))))), ui.wall.panel),
    ui.action, ui.files, credits() || '',
    h('section.recipe', h('h2', t('share.recipe')), h('p', t('share.recipe.help')),
      S.settings.fast && h('p.note', icon('warn', 18), t('speed.warning')), h('p.muted', t('share.recipe.privacy')),
      h('a.btn', { href: `api/${projectPath('/recipe')}`, download: `${p.name}.json`, onclick: saveFirst }, icon('download', 18), t('share.recipe.download'))))));
  watcher = new ResizeObserver(() => ui.wall?.place());
  watcher.observe(ui.photo);
  wall();
  action();
  files();
  paint();
}
export const leave = () => { root = null; watcher?.disconnect(); watcher = null; };

/** Le cadre du fond d'écran ne se montre que si ce format est coché. */
function wall() {
  const on = chosen.has('screen');
  ui.wall.panel.hidden = !on;
  ui.wall.overlay.hidden = !on || !ui.photo.querySelector('img');
  if (on) ui.wall.place();
}

export function update(what, job) {
  if (!root || !ui.action) return;
  if (what === 'job' || what === 'jobdone') action();
  if (what !== 'jobdone' || job?.state !== 'done') return;
  if (job.kind === 'export') { fresh = new Set((job.result || []).map((f) => f.name)); files(true); }
  if (job.kind === 'build') paint();
}

async function paint() {
  const el = root;
  const blob = await attempt(async () => {
    const r = await image(projectPath('/preview'), { recipe: R.value });
    const found = (r.headers.get('X-Size') || '').split(',').map(Number);
    size = found.length === 2 && found.every((v) => v > 0) ? found : null;
    return r.blob();
  });
  if (root !== el || !blob) return;
  if (picture) URL.revokeObjectURL(picture);
  picture = URL.createObjectURL(blob);
  ui.photo.replaceChildren(h('img', { src: picture, onload: wall, alt: t('develop.image.alt', { name: S.project.name }) }), ui.wall.overlay);
  wall();
}

/** Le lien télécharge la recette du serveur : elle doit contenir le tout dernier réglage. */
async function saveFirst(e) {
  const a = e.currentTarget;
  if (a.dataset.saved) { delete a.dataset.saved; return; }
  e.preventDefault();
  await flush();
  a.dataset.saved = '1';
  a.click();
}

function action() {
  const kind = ['export', 'build'].find((k) => jobRunning(k));
  if (kind) {
    if (!ui.bar) {
      ui.bar = progress(0, t(`job.${kind}`));
      ui.text = h('p');
      ui.action.replaceChildren(ui.text, ui.bar, button(t('common.cancel'), cancelJob));
    }
    ui.bar.set(S.job.progress);
    const { code, params } = S.job.step;
    ui.text.textContent = code === 'export.write' ? t('step.export.write', { format: t(`format.${params.format}`) }) : stepText(S.job.step);
    return;
  }
  ui.bar = null;
  if (!S.project.heavy.ready) { // l'image et sa recette doivent correspondre
    ui.action.replaceChildren(h('p.note', icon('warn', 18), t('share.stale')),
      S.project.heavy.error ? button(t('stack.gosort'), () => go('sort')) : primary(t('stack.update'), build));
    return;
  }
  ui.action.replaceChildren(primary(tn('share.export', chosen.size), async () => {
    await flush();
    startJob(() => post(projectPath('/export'), { formats: [...chosen], screen: screen() }));
  }, { disabled: !chosen.size }));
}

async function files(show = false) {
  const el = root;
  const found = await attempt(() => get(projectPath('/exports')));
  if (root !== el || !found?.length) return;
  const row = (f) => {
    const href = `api/${projectPath(`/exports/${encodeURIComponent(f.name)}`)}`;
    return h('li', { class: fresh.has(f.name) ? 'fresh' : '' },
      h('span.f-name', h('strong', { title: f.path }, f.name), h('span.muted', `${t(`format.${f.kind}`)} · ${bytes(f.size)} · ${date(f.date)}`)),
      /\.(jpe?g|png)$/i.test(f.name) && h('a.icon-btn', { href, target: '_blank', rel: 'noopener', title: t('share.open'), 'aria-label': t('share.openfile', { name: f.name }) }, icon('open')),
      h('a.icon-btn', { href, download: f.name, title: t('share.download'), 'aria-label': t('share.downloadfile', { name: f.name }) }, icon('download')));
  };
  // Les images d'abord, leur recette ensuite, sans changer l'ordre des dates
  const stem = (f) => f.name.replace(/(-web|-\d+x\d+)?\.\w+$/, '');
  found.sort((a, b) => (stem(a) === stem(b) ? (a.kind === 'recipe') - (b.kind === 'recipe') : 0));
  const folder = found[0].path.slice(0, -found[0].name.length - 1);
  ui.files.replaceChildren(h('h2', show ? t('share.done') : t('share.files')), h('ul', found.slice(0, 40).map(row)),
    h('p.muted', t('share.folder'), ' ', h('bdi', folder)));
  if (show) announce(t('share.done'));
}
