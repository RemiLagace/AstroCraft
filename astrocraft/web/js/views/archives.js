// Archives publiques : chercher un objet, voir ce que de vrais observatoires en ont, télécharger.
import { attempt, errorText, get, post } from '../api.js';
import { bytes, date, exposure, filterLong, has, language, t, tn } from '../i18n.js';
import { button, h, icon, link, primary, put, toast, uid } from '../dom.js';
import { S, createProject, go, projectPath, startJob } from '../state.js';

let root = null;
let info = null; // sources et cibles suggérées
let search = null; // {query, results: {source: {sets, error}}} ; survit à un changement de langue
let ui = {};

export async function render(el) {
  root = el;
  ui = {};
  ui.query = h('input', {
    type: 'search', maxlength: 80, value: search?.query || '', placeholder: t('archive.search.example'),
    'aria-label': t('archive.search'), spellcheck: 'false',
  });
  ui.ideas = h('div.ideas');
  ui.results = h('div.archive-results');
  el.append(h('div.archives',
    h('h1', t('archive.title')), h('p.muted', t('archive.help')),
    h('form.archive-search', { onsubmit: (e) => { e.preventDefault(); start(ui.query.value); } },
      ui.query, h('button.btn.primary', { type: 'submit' }, t('archive.go'))),
    ui.ideas, h('p.muted.small', t('archive.privacy')), ui.results));
  info = info || await attempt(() => get('archives/sources'));
  if (root !== el || !info) return;
  ui.ideas.replaceChildren(h('span.muted', t('archive.ideas')), ...info.suggestions.map((s) =>
    button(s.name[language()] || s.name.en, () => { ui.query.value = s.id; start(s.id); }, { class: 'small' })));
  if (search) draw();
  else ui.query.focus();
}
export const leave = () => { root = null; };

function start(query) {
  const wanted = query.trim();
  if (!wanted || !info) return;
  search = { query: wanted, results: {} };
  draw();
  info.sources.forEach((s) => ask(search, s.id));
}

/** Chaque source répond à son rythme : ses résultats s'affichent dès qu'ils arrivent. */
async function ask(mine, source) {
  delete mine.results[source];
  fill(source);
  try {
    const answer = await get(`archives/search?q=${encodeURIComponent(mine.query)}&source=${source}`);
    mine.results[source] = { sets: answer.sets };
  } catch (error) {
    mine.results[source] = { error };
  }
  if (mine === search) fill(source);
}

function draw() {
  ui.sections = {};
  ui.results.replaceChildren(...info.sources.map((s) => {
    const body = h('div.archive-sets', { 'aria-live': 'polite' });
    ui.sections[s.id] = body;
    return h('section', h('h2', t(`source.${s.id}`)), h('p.muted', t(`source.${s.id}.help`)), body);
  }));
  info.sources.forEach((s) => fill(s.id));
}

function fill(source) {
  const body = root && ui.sections?.[source];
  if (!body) return;
  const result = search.results[source];
  if (!result) body.replaceChildren(h('p.searching', h('i'), t('archive.searching')));
  else if (result.error?.code === 'archive_not_found') {
    // Un nom inconnu l'est pour toutes les sources : une seule explication suffit
    ui.results.replaceChildren(h('p.note', { role: 'status' }, icon('warn', 18), errorText(result.error)));
    ui.sections = {};
  } else if (result.error) {
    body.replaceChildren(h('p.note', icon('warn', 18), errorText(result.error)),
      button(t('common.retry'), () => ask(search, source)));
  } else if (!result.sets.length) body.replaceChildren(h('p.muted', t('archive.none')));
  else {
    const cards = result.sets.map(card);
    const more = cards.splice(3);
    body.replaceChildren(...cards);
    if (more.length) {
      const all = link(tn('archive.more', more.length), () => { all.remove(); put(body, more); });
      body.append(all);
    }
  }
}

// --------------------------------------------------------------- un ensemble

function filterName(f) {
  if (has(`filter.${f.name}`)) return filterLong(f.name);
  const w = f.wavelength;
  if (!w) return f.name;
  return `${f.name} (${w > 750 ? t('light.infrared') : w < 400 ? t('light.ultraviolet') : t('light.visible')})`;
}

function card(set) {
  const stack = set.kind === 'exposures';
  const chosen = new Set(set.filters.filter((f) => f.chosen).map((f) => f.name));
  // Certaines caméras donnent 140 Mo par photo : on en propose moins d'emblée
  let limit = set.filters[0].bytes > 6e7 ? 5 : info.per_filter;
  const most = Math.max(...set.filters.map((f) => f.count));
  const summary = h('p.archive-size', { role: 'status' });
  const id = uid();
  const go_ = primary([icon('download', 18), t('archive.download')], async () => {
    go_.disabled = true;
    await download(set, [...chosen], limit);
    go_.disabled = false;
  });
  function count() {
    const used = set.filters.filter((f) => chosen.has(f.name));
    const files = used.reduce((n, f) => n + Math.min(f.count, limit), 0);
    const size = used.reduce((n, f) => n + Math.min(f.count, limit) * f.bytes, 0);
    const known = used.every((f) => f.bytes !== null);
    const what = stack ? tn('count.photos', files) : tn('archive.images', files);
    summary.replaceChildren(h('strong', known ? bytes(size) : t('archive.size.unknown')), ` · ${what}`);
    go_.disabled = !files;
  }
  const choices = set.filters.map((f) => h('label.check', { title: t('archive.original', { name: f.original }) },
    h('input', { type: 'checkbox', checked: chosen.has(f.name), onchange: (e) => { if (e.target.checked) chosen.add(f.name); else chosen.delete(f.name); count(); } }),
    h('span', filterName(f)),
    h('span.muted', stack ? t('archive.filter.photos', { n: f.count, time: exposure(f.exposure) })
      : f.exposure ? exposure(f.exposure) : '')));
  const limits = [5, info.per_filter, 25, 50, info.max_per_filter].filter((n, i, all) => i < 2 || all[i - 1] < most);
  count();
  const when = [set.date, set.date_end].filter((d, i, all) => d && all.indexOf(d) === i).map((d) => date(`${d}T12:00:00`, false)); // à midi, le jour reste le même dans tous les fuseaux
  const facts = [set.title, set.instrument, set.place].filter(Boolean).join(' · ');
  return h('article.archive-set', { 'aria-labelledby': id },
    h('div.archive-photo', set.preview && h('img', {
      src: `api/archives/preview/${set.id}`, alt: t('archive.preview', { name: set.title }), loading: 'lazy', decoding: 'async',
      onerror: (e) => e.target.classList.add('broken'),
    }), h('span', { class: stack ? 'kind-label stack' : 'kind-label' }, stack ? t('archive.kind.exposures') : t('archive.kind.finished'))),
    h('div.archive-text',
      h('h3', { id }, set.telescope), h('p.muted', facts, when.length > 0 && h('br'), when.join(' – ')),
      h('div.archive-filters', choices),
      stack && most > 5 && h('label.archive-limit', t('archive.limit'), h('select', {
        value: String(limit), onchange: (e) => { limit = Number(e.target.value); count(); },
      }, limits.map((n) => h('option', { value: String(n) }, n)))),
      h('div.archive-act', go_, summary),
      h('p.archive-credit', t('archive.credit', { credit: set.credit }), ' ',
        set.license ? t('archive.license.noncommercial') : t('archive.license.free'))));
}

async function download(set, filters, limit) {
  if (S.job?.state === 'running') { toast(t('err.busy'), { error: true }); return; }
  // Une image déjà empilée ne se mélange pas à des photos : elle a son propre projet
  const apart = !S.project || (S.project.counts.light > 0 && set.kind === 'finished');
  if (apart && !await attempt(() => createProject(t('archive.project', { name: set.title, source: t(`source.${set.source}`) })))) return;
  const started = await startJob(() => post(projectPath('/archives'), { set: set.id, filters, per_filter: limit }));
  if (started) go('sort');
}
