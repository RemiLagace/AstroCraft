// Défauts du capteur : on les entoure sur une vraie photo, et l'utilisateur tranche s'il le veut.
import { attempt, get } from './api.js';
import { num, t, tn } from './i18n.js';
import { button, details, h, icon, segmented, svg } from './dom.js';
import { S, patchProject, projectPath } from './state.js';

let made = null; // le panneau survit aux rafraîchissements de l'écran, avec le défaut choisi

export function pixelsPanel() {
  const p = S.project;
  const key = `${p.id} ${p.heavy.reference} ${p.counts.light} ${p.counts.dark} ${document.documentElement.lang}`;
  if (made?.key !== key) made = { key, el: build() };
  return made.el;
}

const same = (a, b) => a.every((v, i) => v === b[i]);

function build() {
  const body = h('div.defects', { 'aria-live': 'polite' });
  let data = null;
  const load = async (open) => {
    if (!open || data) return;
    body.replaceChildren(h('p.muted', t('pixels.searching')));
    data = await attempt(() => get(projectPath('/pixels')));
    if (data) show(body, data);
    else body.replaceChildren(h('p.muted', t('pixels.unavailable')));
  };
  return h('section.panel', h('p', t('pixels.help')), details(t('pixels.show'), false, load, body));
}

function show(body, data) {
  const all = [...data.dead, ...data.isolated];
  if (!all.length) {
    body.replaceChildren(h('p', icon('check', 18), ' ', t('pixels.none')));
    return;
  }
  let choice = data.choice;
  let current = 0;
  const radius = data.width / 85;
  const group = (d) => (d.kind === 'dead' ? 'dead' : 'isolated');
  const kept = (d) => !choice[group(d)] || choice.keep.some((b) => same(b, d.box));

  const marks = all.map((d) => {
    const [x0, y0, x1, y1] = d.box;
    return svg('ellipse', {
      cx: (x0 + x1 + 1) / 2, cy: (y0 + y1 + 1) / 2,
      rx: radius + (x1 - x0) / 2, ry: radius + (y1 - y0) / 2,
    });
  });
  marks.forEach((m, i) => m.addEventListener('click', () => { current = i; draw(); }));
  const picture = h('div.defects-photo',
    h('img', { src: `api/${projectPath('/pixels/photo')}`, alt: t('pixels.photo.alt', { name: data.photo }) }),
    svg('svg', { viewBox: `0 0 ${data.width} ${data.height}`, 'aria-hidden': 'true' }, ...marks));

  const close = h('img', { alt: '' });
  const what = h('strong');
  const where = h('span.muted');
  const one = h('div');
  const move = (n) => { current = (current + n + all.length) % all.length; draw(); };
  const inspector = h('div.defects-one',
    h('div.defects-nav', button(icon('left', 18), () => move(-1), { 'aria-label': t('pixels.previous') }),
      h('div', what, where),
      button(icon('right', 18), () => move(1), { 'aria-label': t('pixels.next') })),
    close, h('div.defects-sides', h('span', t('pixels.before')), h('span', t('pixels.after'))), one);

  const save = async (next) => {
    const project = await attempt(() => patchProject({ pixels: next }));
    choice = S.project.pixels;
    draw();
    return project;
  };
  const answer = (value, onchange, label) => segmented(label, [
    { value: true, label: t('pixels.fix') }, { value: false, label: t('pixels.keep') }], value, onchange);
  const rules = h('div.defects-rules');

  let zoomed = -1;
  function draw() {
    const d = all[current];
    const [x0, y0, x1, y1] = d.box;
    marks.forEach((m, i) => m.setAttribute('class',
      `${all[i].kind} ${kept(all[i]) ? 'kept' : ''} ${i === current ? 'current' : ''}`));
    if (zoomed !== current) {
      zoomed = current;
      close.src = `api/${projectPath(`/pixels/zoom?x=${Math.round((x0 + x1) / 2)}&y=${Math.round((y0 + y1) / 2)}`)}`;
      close.alt = t('pixels.zoom.alt');
    }
    what.textContent = d.count > 1 ? tn('pixels.kind.group', d.count) : t(`pixels.kind.${d.kind}`);
    where.textContent = t('pixels.position', { i: num(current + 1), n: num(all.length) });
    const on = choice[group(d)];
    one.replaceChildren(on
      ? answer(!kept(d), (fix) => save({ ...choice, keep: fix ? choice.keep.filter((b) => !same(b, d.box)) : [...choice.keep, d.box] }), t('pixels.this'))
      : h('p.muted', t('pixels.alloff')));
    rules.replaceChildren(...['dead', 'isolated'].filter((k) => data.total[k]).map((k) => h('div.field',
      h('h3', h('i.swatch', { class: k }), tn(`pixels.${k}`, data.total[k])), h('p.muted', t(`pixels.${k}.help`)),
      answer(choice[k], (v) => save({ ...choice, [k]: v }), tn(`pixels.${k}`, data.total[k])))));
  }
  draw();
  const partial = data.isolated.length < data.total.isolated || data.dead.reduce((n, d) => n + d.count, 0) < data.total.dead;
  body.replaceChildren(rules, h('div.defects-grid', picture, inspector),
    h('p.muted', t('pixels.legend', { name: data.photo }), partial ? ` ${t('pixels.some', { n: num(all.length) })}` : ''));
}
