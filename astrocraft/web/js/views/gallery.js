// Photos gardées dans un télescope intelligent : les voir, puis les copier dans un projet.
import { attempt, errorText, post } from '../api.js';
import { bytes, date, has, num, t, tn } from '../i18n.js';
import { button, details, h, icon, primary, put, toast, uid } from '../dom.js';
import { S, createProject, go, projectPath, startJob } from '../state.js';

let root = null;
let found = null; // {host, sets} ou {error} ; survit à un changement de langue
let entered = null; // adresse inscrite, gardée même si rien n'y répond
let round = 0;

export function render(el) {
  root = el;
  if (found?.sets) draw();
  else search();
}
export const leave = () => { root = null; };

const saved = () => localStorage.getItem('gallery') || '';

/** Une adresse inscrite à la main sert d'abord ; si elle a changé, on cherche sur le réseau. */
async function search(host = saved(), typed = false) {
  const mine = ++round;
  if (typed) entered = host;
  found = null;
  draw();
  let next;
  try {
    next = await post('gallery', { host: host || null });
    if (typed) localStorage.setItem('gallery', host);
  } catch (error) {
    if (host && !typed) {
      if (mine === round) search('');
      return;
    }
    next = { error };
  }
  if (mine !== round) return;
  found = next;
  draw();
}

function draw() {
  if (!root) return;
  const host = h('input', { value: entered ?? saved(), required: true, spellcheck: 'false', maxlength: 253, 'aria-label': t('connect.host') });
  const status = h('div.gallery-status', { role: 'status' });
  if (!found) put(status, h('p.searching', h('i'), t('gallery.searching')));
  else if (found.error) put(status, h('p.note', icon('warn', 18), errorText(found.error)));
  else put(status, h('p.muted', t(found.sets.length ? 'gallery.found' : 'gallery.empty', { host: found.host })));
  root.replaceChildren(h('div.archives',
    h('h1', t('gallery.title')), h('p.muted', t('gallery.help')), status,
    found && h('div.actions', button(t('gallery.refresh'), () => search())),
    found && details(t('connect.manual'), Boolean(found.error), null, h('form.archive-search', {
      onsubmit: (e) => { e.preventDefault(); search(host.value.trim(), true); },
    }, host, h('button.btn', { type: 'submit' }, t('gallery.look')))),
    h('div.archive-sets', (found?.sets || []).map(card))));
}

const nameOf = (set) => (has(`gallery.name.${set.name}`) ? t(`gallery.name.${set.name}`) : set.name.replace(/_/g, ' '));

/** Soleil et Lune : « Embellir » est réglé pour le ciel profond et les abîme. */
const bright = (set) => /^(Solar|Lunar)_/.test(set.name) && set.kinds.some((k) => k.name === 'photos');

function card(set) {
  const chosen = new Set(set.kinds.filter((k) => k.chosen).map((k) => k.name));
  const summary = h('p.archive-size', { role: 'status' });
  const id = uid();
  const copy = primary([icon('download', 18), t(S.project ? 'gallery.copy.here' : 'gallery.copy')], async () => {
    copy.disabled = true;
    await download(set, [...chosen]);
    copy.disabled = false;
  });
  function count() {
    const used = set.kinds.filter((k) => chosen.has(k.name));
    const sum = (key) => used.reduce((n, k) => n + k[key], 0);
    summary.replaceChildren(h('strong', bytes(sum('bytes'))), ` · ${tn('gallery.files', sum('count'))}`);
    copy.disabled = !used.length;
  }
  count();
  return h('article.archive-set', { 'aria-labelledby': id },
    h('div.archive-photo', set.preview && h('img', {
      src: `api/gallery/preview/${set.id}`, alt: t('archive.preview', { name: nameOf(set) }), loading: 'lazy', decoding: 'async',
      onerror: (e) => e.target.classList.add('broken'),
    })),
    h('div.archive-text',
      h('h3', { id }, nameOf(set)), h('p.muted', date(set.date)),
      h('div.gallery-kinds', set.kinds.map((k) => h('label.check',
        h('input', { type: 'checkbox', checked: chosen.has(k.name), onchange: (e) => { if (e.target.checked) chosen.add(k.name); else chosen.delete(k.name); count(); } }),
        h('span', h('span', `${t(`gallery.kind.${k.name}`)} (${num(k.count)})`), h('small.muted', t(`gallery.kind.${k.name}.help`)))))),
      bright(set) && h('p.note', icon('warn', 18), t('gallery.bright')),
      h('div.archive-act', copy, summary)));
}

async function download(set, kinds) {
  if (S.job?.state === 'running') { toast(t('err.busy'), { error: true }); return; }
  if (!S.project && !await attempt(() => createProject(nameOf(set)))) return;
  const started = await startJob(() => post(projectPath('/gallery'), { set: set.id, kinds }));
  if (started) go('sort');
}
