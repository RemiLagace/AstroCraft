// Nuages partiels : la zone voilée est surlignée, avec le choix de la retirer ou non.
import { attempt, get } from './api.js';
import { filterLong, num, percent, t, tn } from './i18n.js';
import { button, details, h, icon, segmented, svg } from './dom.js';
import { S, patchProject, projectPath } from './state.js';

let made = null; // le panneau survit aux rafraîchissements, avec la photo choisie

export function cloudsPanel() {
  const p = S.project;
  if (!p.built.length) return null; // un nuage se trouve en comparant les photos empilées
  const key = `${p.id} ${p.built.map((b) => `${b.filter}${b.count}${b.exposure}`)} ${document.documentElement.lang}`;
  if (made?.id !== p.id || (made.key !== key && p.heavy.ready)) made = { id: p.id, key, el: build() };
  return made.el;
}

function build() {
  const body = h('div.defects', { 'aria-live': 'polite' });
  let data = null;
  const load = async (open) => {
    if (!open || data) return;
    data = await attempt(() => get(projectPath('/clouds')));
    if (data) show(body, data);
  };
  return h('section.panel', h('p', t('clouds.help')), details(t('clouds.show'), false, load, body));
}

/** Zone surlignée : cases remplies, et trait sur le bord extérieur seulement. */
function outline(d) {
  const w = d.width / d.zones[0].length;
  const v = d.height / d.zones.length;
  const on = (y, x) => d.zones[y]?.[x] === '1';
  let fill = '';
  let edge = '';
  d.zones.forEach((row, y) => [...row].forEach((c, x) => {
    if (c !== '1') return;
    const [x0, y0, x1, y1] = [x * w, y * v, (x + 1) * w, (y + 1) * v];
    fill += `M${x0} ${y0}H${x1}V${y1}H${x0}Z`;
    if (!on(y - 1, x)) edge += `M${x0} ${y0}H${x1}`;
    if (!on(y + 1, x)) edge += `M${x0} ${y1}H${x1}`;
    if (!on(y, x - 1)) edge += `M${x0} ${y0}V${y1}`;
    if (!on(y, x + 1)) edge += `M${x1} ${y0}V${y1}`;
  }));
  return [svg('path', { d: fill, class: 'zone' }), svg('path', { d: edge, class: 'edge' })];
}

function show(body, { clouds, choice }) {
  if (!clouds.length) {
    body.replaceChildren(h('p', icon('check', 18), ' ', t('clouds.none')));
    return;
  }
  let current = 0;
  let shown = -1;
  const img = h('img');
  const lines = svg('svg', { 'aria-hidden': 'true' });
  const close = h('img', { alt: t('clouds.zoom.alt') });
  const where = h('strong');
  const which = h('span.muted');
  const loss = h('p');
  const caption = h('p.muted');
  const one = h('div');
  const rules = h('div.defects-rules');
  const move = (n) => { current = (current + n + clouds.length) % clouds.length; draw(); };
  const answer = (value, onchange, label) => segmented(label, [
    { value: true, label: t('clouds.remove') }, { value: false, label: t('clouds.keep') }], value, onchange);
  const save = async (next) => {
    await attempt(() => patchProject({ clouds: next }));
    choice = S.project.clouds;
    draw();
  };

  function draw() {
    const d = clouds[current];
    const kept = !choice.mask || choice.keep.includes(d.photo);
    if (shown !== current) {
      shown = current;
      const id = encodeURIComponent(d.photo);
      img.src = `api/${projectPath(`/trails/${id}/photo`)}`;
      img.alt = t('clouds.photo.alt', { name: d.name });
      img.style.aspectRatio = `${d.width} / ${d.height}`;
      close.src = `api/${projectPath(`/clouds/${id}/zoom`)}`;
      lines.setAttribute('viewBox', `0 0 ${d.width} ${d.height}`);
      lines.replaceChildren(...outline(d));
      loss.textContent = t('clouds.loss', { part: percent(d.part), loss: percent(1 - d.veil) });
      caption.textContent = t('clouds.legend', { name: d.name });
    }
    lines.setAttribute('class', kept ? 'kept' : '');
    where.textContent = t('clouds.position', { i: num(current + 1), n: num(clouds.length) });
    which.textContent = filterLong(d.filter);
    one.replaceChildren(choice.mask
      ? answer(!kept, (remove) => save({ ...choice, keep: remove ? choice.keep.filter((k) => k !== d.photo) : [...choice.keep, d.photo] }), t('clouds.this'))
      : h('p.muted', t('clouds.alloff')));
    rules.replaceChildren(h('div.field', h('h3', tn('clouds.found', clouds.length)),
      h('p.muted', t('clouds.keep.help')), answer(choice.mask, (mask) => save({ ...choice, mask }), tn('clouds.found', clouds.length))));
  }
  draw();
  body.replaceChildren(rules, h('div.defects-grid', h('div.defects-photo', img, lines),
    h('div.defects-one',
      h('div.defects-nav', button(icon('left', 18), () => move(-1), { 'aria-label': t('clouds.previous') }),
        h('div', where, which), button(icon('right', 18), () => move(1), { 'aria-label': t('clouds.next') })),
      close, h('div.defects-sides', h('span', t('clouds.before')), h('span', t('clouds.after'))), loss, one)), caption);
}
