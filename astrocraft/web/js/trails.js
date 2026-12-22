// Traces de satellites : surlignées photo par photo, avec le choix de les retirer ou non.
import { attempt, get } from './api.js';
import { filterLong, num, t, tn } from './i18n.js';
import { button, details, h, icon, segmented, svg } from './dom.js';
import { S, patchProject, projectPath } from './state.js';

let made = null; // le panneau survit aux rafraîchissements, avec la trace choisie

export function trailsPanel() {
  const p = S.project;
  if (!p.built.length) return null; // les traces se confirment en comparant les photos empilées
  const key = `${p.id} ${p.built.map((b) => `${b.filter}${b.count}${b.trails}`)} ${p.heavy.ready} ${document.documentElement.lang}`;
  if (made?.id !== p.id || (made.key !== key && p.heavy.ready)) made = { id: p.id, key, el: build() };
  return made.el;
}

const same = (a, b) => a.every((v, i) => v === b[i]);

function build() {
  const body = h('div.defects', { 'aria-live': 'polite' });
  let data = null;
  const load = async (open) => {
    if (!open || data) return;
    data = await attempt(() => get(projectPath('/trails')));
    if (data) show(body, data);
  };
  return h('section.panel', h('p', t('trails.help')), details(t('trails.show'), false, load, body));
}

function show(body, { photos, trails, choice }) {
  if (!trails.length) {
    body.replaceChildren(h('p', icon('check', 18), ' ', t('trails.none')));
    return;
  }
  let current = 0;
  let shown = null;
  let zoomed = -1;
  const name = (d) => [d.photo, ...d.line];
  const kept = (d) => !choice.mask || choice.keep.some((k) => same(k, name(d)));
  const count = Object.keys(photos).length;

  const img = h('img');
  const lines = svg('svg', { 'aria-hidden': 'true' });
  const close = h('img', { alt: t('trails.zoom.alt') });
  const where = h('strong');
  const which = h('span.muted');
  const caption = h('p.muted');
  const one = h('div');
  const rules = h('div.defects-rules');
  const move = (n) => { current = (current + n + trails.length) % trails.length; draw(); };
  const answer = (value, onchange, label) => segmented(label, [
    { value: true, label: t('trails.remove') }, { value: false, label: t('trails.keep') }], value, onchange);
  const save = async (next) => {
    await attempt(() => patchProject({ trails: next }));
    choice = S.project.trails;
    draw();
  };

  /** Deux traits de chaque côté du couloir : la trace reste visible au milieu. */
  function outline(d, width) {
    const [x0, y0, x1, y1] = d.line;
    const length = Math.hypot(x1 - x0, y1 - y0) || 1;
    const side = Math.max(d.half * 1.3, width / 130);
    const nx = (-(y1 - y0) / length) * side;
    const ny = ((x1 - x0) / length) * side;
    return svg('polygon', { points: [[x0 + nx, y0 + ny], [x1 + nx, y1 + ny], [x1 - nx, y1 - ny], [x0 - nx, y0 - ny]].map((p) => p.join(',')).join(' ') });
  }

  function draw() {
    const d = trails[current];
    const photo = photos[d.photo];
    if (shown !== d.photo) {
      shown = d.photo;
      img.src = `api/${projectPath(`/trails/${encodeURIComponent(d.photo)}/photo`)}`;
      img.alt = t('trails.photo.alt', { name: photo.name });
      img.style.aspectRatio = `${photo.width} / ${photo.height}`;
      lines.setAttribute('viewBox', `0 0 ${photo.width} ${photo.height}`);
      caption.textContent = t('trails.legend', { name: photo.name });
    }
    lines.replaceChildren(...trails.map((o, i) => [o, i]).filter(([o]) => o.photo === d.photo).map(([o, i]) => {
      const mark = outline(o, photo.width);
      mark.setAttribute('class', `${kept(o) ? 'kept' : ''} ${i === current ? 'current' : ''}`);
      mark.addEventListener('click', () => { current = i; draw(); });
      return mark;
    }));
    if (zoomed !== current) {
      zoomed = current;
      const [x0, y0, x1, y1] = d.line;
      close.src = `api/${projectPath(`/trails/${encodeURIComponent(d.photo)}/zoom?x0=${x0}&y0=${y0}&x1=${x1}&y1=${y1}`)}`;
    }
    where.textContent = t('trails.position', { i: num(current + 1), n: num(trails.length) });
    which.textContent = filterLong(photo.filter);
    one.replaceChildren(choice.mask
      ? answer(!kept(d), (remove) => save({ ...choice, keep: remove ? choice.keep.filter((k) => !same(k, name(d))) : [...choice.keep, name(d)] }), t('trails.this'))
      : h('p.muted', t('trails.alloff')));
    rules.replaceChildren(h('div.field', h('h3', tn('trails.found', trails.length), ' ', h('span.muted', tn('trails.photos', count))),
      h('p.muted', t('trails.keep.help')), answer(choice.mask, (mask) => save({ ...choice, mask }), tn('trails.found', trails.length))));
  }
  draw();
  body.replaceChildren(rules, h('div.defects-grid', h('div.defects-photo', img, lines),
    h('div.defects-one',
      h('div.defects-nav', button(icon('left', 18), () => move(-1), { 'aria-label': t('trails.previous') }),
        h('div', where, which), button(icon('right', 18), () => move(1), { 'aria-label': t('trails.next') })),
      h('span.muted', t('trails.before')), close, h('span.muted', t('trails.after')), one)), caption);
}
