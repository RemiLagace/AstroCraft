// Accueil : les grands choix, projets récents, ouverture d'une recette.
import { attempt, errorText, get, post, upload } from '../api.js';
import { date, label, t, tn } from '../i18n.js';
import { button, dialog, h, icon, iconButton, primary, toast } from '../dom.js';
import { S, createProject, go, openProject, pollRig, projectPath, setProject, startJob } from '../state.js';

let root = null;

export async function render(el) {
  root = el;
  const recent = h('div.recent');
  const file = h('input', {
    type: 'file', accept: '.json,.jpg,.jpeg,.png,.tif,.tiff', hidden: true, 'aria-label': t('home.recipe'),
    onchange: (e) => { if (e.target.files[0]) openRecipe(e.target.files[0]); e.target.value = ''; },
  });
  el.append(h('div.home',
    h('h1', t('home.title')),
    h('div.choices',
      choice('folder', 'photos', fromFolder),
      choice('download', 'gallery', () => { setProject(null); go('gallery', null); }),
      choice('telescope', 'telescope', () => { setProject(null); go('capture', null); }),
      choice('simulator', 'simulator', trySimulator),
      choice('archive', 'archives', () => { setProject(null); go('archives', null); })),
    h('div.home-more', recent,
      h('section', h('h2', t('home.recipe')), h('p.muted', t('home.recipe.help')),
        button([icon('file'), t('home.recipe.open')], () => file.click()), file)),
    h('p.version', S.info.commit ? t('home.version.commit', S.info) : t('home.version', S.info))));
  const projects = await attempt(() => get('projects'));
  if (root !== el || !projects) return;
  recent.append(h('h2', t('home.recent')), projects.length
    ? h('ul', projects.slice(0, 30).map((p) => h('li', h('a', { href: `#/p/${encodeURIComponent(p.id)}/${p.stacked ? 'develop' : 'sort'}` },
      h('strong', p.name), h('span.muted', date(p.created, false)),
      h('span.tag', p.stacked ? t('home.stacked') : t('home.notstacked'))))))
    : h('p.muted', t('home.recent.none')));
}
export const leave = () => { root = null; };

const choice = (name, key, run) => h('button.choice', { type: 'button', onclick: run },
  icon(name, 40), h('strong', t(`home.${key}`)), h('span', t(`home.${key}.help`)));

async function trySimulator() {
  setProject(null);
  if (!S.rig?.connected) {
    if (!await attempt(() => post('rig/connect', { driver: 'simulator' }))) return;
    await pollRig();
  }
  go('capture', null);
}

/** « sh_2_124_6552d34ff26a… » -> « sh 2 124 » */
const niceName = (path) => (path.split(/[\\/]/).filter(Boolean).pop() || '')
  .replace(/[_\s-]*[0-9a-f]{16,}$/i, '').replace(/[_\s]+/g, ' ').trim();

const autoNamed = new Set(); // projets nommés d'après le dossier : l'objet photographié est plus parlant
export const isAutoNamed = (id) => autoNamed.delete(id);

function fromFolder() {
  pickFolder(async (path) => {
    const project = await attempt(() => createProject(niceName(path)));
    if (!project) return;
    autoNamed.add(project.id);
    await addFolder(path);
    go('sort');
  });
}

export const addFolder = (path) => startJob(() => post(projectPath('/folders'), { path }));

/** Choix d'un dossier du disque, servi par le serveur local. */
export function pickFolder(done, title = t('browse.title')) {
  const shortcuts = h('div.shortcuts');
  const where = h('div.where');
  const folders = h('ul.folders', { tabindex: -1 });
  const problem = h('p.problem', { role: 'alert' });
  const count = h('p.count', { role: 'status' });
  const choose = primary(t('browse.choose'), pick);
  let here = null;

  const read = (path) => get(`browse?path=${encodeURIComponent(path ?? '')}`);
  function drawShortcuts({ shortcuts: all, mount_first: mountFirst }) {
    shortcuts.replaceChildren(...all.map((s) => h('button', {
      type: 'button', class: s.path === here.path ? 'on' : '', title: s.name, onclick: () => open(s.path),
    }, icon(s.name ? 'drive' : 'folder', 17), h('span', s.name ?? label('browse', s.code)))),
    mountFirst ? h('p.muted', t('browse.mount')) : '');
  }
  /** De retour du gestionnaire de fichiers : la clé ouverte ou retirée là-bas se voit sans rien cliquer. */
  async function again() {
    if (!here?.mount_first) return;
    const { path } = here;
    try {
      const next = await read(path);
      if (here.path === path) drawShortcuts(next);
    } catch (e) {
      if (here.path === path) await open(null, errorText(e)); // dossier parti avec sa clé
    }
  }
  /** Le dossier affiché a pu disparaître depuis : le savoir avant de fermer et de créer un projet. */
  async function pick() {
    if (!here) return;
    const { path } = here;
    choose.disabled = true;
    try {
      await read(path);
    } catch (e) {
      if (here.path === path) await open(null, errorText(e));
      return;
    } finally {
      choose.disabled = false;
    }
    if (!box.open || here.path !== path) return; // fenêtre fermée, ou autre dossier ouvert entre-temps
    localStorage.setItem('folder', path);
    box.close();
    done(path);
  }

  async function open(path, trouble = '') {
    let next;
    try {
      next = await read(path);
    } catch (e) {
      problem.textContent = errorText(e);
      // Le dernier dossier choisi était sur une clé retirée : le dire, et montrer autre chose
      if (!here && path) await open(null, problem.textContent);
      return;
    }
    here = next;
    problem.textContent = trouble;
    drawShortcuts(here);
    where.replaceChildren(iconButton('up', t('browse.up'), () => open(here.parent), { disabled: !here.parent }),
      h('span', { title: here.path }, h('bdi', here.path)));
    folders.replaceChildren(...here.folders.map((f) => h('li', h('button', {
      type: 'button', onclick: () => open(f.path),
    }, icon('folder', 18), h('span', f.name)))));
    if (!here.folders.length) folders.append(h('li.muted.none', t('browse.empty')));
    folders.scrollTop = 0;
    count.textContent = here.fits ? tn('browse.fits', here.fits) : t('browse.nofits');
  }
  const box = dialog(title, h('div.browse', shortcuts, h('div', where, problem, folders, h('div.dialog-foot', count, choose))),
    { wide: true, onclose: () => window.removeEventListener('focus', again) });
  window.addEventListener('focus', again);
  open(localStorage.getItem('folder'));
}

export async function openRecipe(file) {
  const answer = await attempt(() => upload('recipes/open', file));
  if (!answer) return;
  const project = answer.project;
  if (project?.counts) setProject(project);
  else if (await attempt(async () => { await openProject(project?.id ?? project); return true; }) === undefined) return;
  if (!answer.same_algorithms) toast(t(answer.fast ? 'recipe.fast' : 'recipe.otherversion'));
  go('sort');
}
