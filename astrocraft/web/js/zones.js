// Fond du ciel « sur mesure » : des cercles posés sur les objets à protéger.
// Ils sont enregistrés dans le repère de l'image d'origine : recadrer ou tourner ne les déplace pas.
import { t } from './i18n.js';
import { edit, R } from './recipe.js';
import { button, h, icon, link } from './dom.js';

const MAX = 12;
let gesture = 0;
const clamp = (v, a, b) => Math.min(Math.max(v, a), b);

/** `getImage` rend l'<img> de l'aperçu ; `getPlace`, la correspondance donnée par le serveur. */
export function zonesTool(getImage, getPlace) {
  const overlay = h('div.zones');
  const list = h('div.zone-list');
  const panel = h('div.field', h('h3', t('param.zones')), h('p.muted', t('param.zones.help')), list);
  let picked = 0;

  const toSource = ([a, b, c, d, e, f], x, y) => [a * x + b * y + c, d * x + e * y + f];
  function toView([a, b, c, d, e, f], x, y) {
    const k = a * e - b * d;
    return [(e * (x - c) - b * (y - f)) / k, (a * (y - f) - d * (x - c)) / k];
  }
  const save = (zones, key) => edit({ zones }, key);
  const replace = (i, zone, key) => save(R.value.zones.map((z, n) => (n === i ? zone : z)), key);

  /** Nouveau cercle au milieu de ce qui est affiché. */
  function fresh() {
    const m = getPlace();
    if (!m) return [0.5, 0.5, 0.15];
    const [x, y] = toSource(m, 0.5, 0.5);
    return [clamp(x, 0, 1), clamp(y, 0, 1), 0.18 / m[6]];
  }
  function add() {
    picked = R.value.zones.length;
    save([...R.value.zones, fresh()]);
    overlay.children[picked]?.focus();
  }

  function circle(i) {
    const el = h('div.zone', { tabindex: 0, role: 'group', 'aria-label': t('zones.circle', { i: i + 1 }) },
      h('i.zone-grip', { title: t('zones.resize') }));
    el.addEventListener('focus', () => { picked = i; draw(); });
    el.addEventListener('click', (e) => e.stopPropagation()); // sinon la loupe s'ouvre
    el.addEventListener('pointerdown', (e) => {
      const m = getPlace();
      if (e.button || !m) return;
      e.preventDefault();
      el.focus({ preventScroll: true });
      el.setPointerCapture(e.pointerId);
      const box = overlay.getBoundingClientRect();
      const [x0, y0, r0] = R.value.zones[i];
      const grip = e.target !== el;
      const at = (p) => [(p.clientX - box.left) / box.width, (p.clientY - box.top) / box.height];
      const from = at(e);
      const [cx, cy] = toView(m, x0, y0);
      const key = `#zone${++gesture}`;
      const move = (p) => {
        const [px, py] = at(p);
        if (grip) {
          const r = Math.hypot(px - cx, ((py - cy) * box.height) / box.width) / m[6];
          replace(i, [x0, y0, clamp(r, 0.01, 1)], key);
        } else {
          const [x, y] = toSource(m, cx + px - from[0], cy + py - from[1]);
          replace(i, [clamp(x, 0, 1), clamp(y, 0, 1), r0], key);
        }
      };
      const end = () => el.removeEventListener('pointermove', move);
      el.addEventListener('pointermove', move);
      el.addEventListener('pointerup', end, { once: true });
      el.addEventListener('pointercancel', end, { once: true });
    });
    el.addEventListener('keydown', (e) => {
      const m = getPlace();
      const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
      const grow = { '+': 1.08, '=': 1.08, '-': 1 / 1.08 }[e.key];
      if (!m || !(d || grow || e.key === 'Delete' || e.key === 'Backspace')) return;
      e.preventDefault();
      e.stopPropagation();
      const [x, y, r] = R.value.zones[i];
      if (grow) replace(i, [x, y, clamp(r * grow, 0.01, 1)], 'zone-keys');
      else if (d) {
        const [vx, vy] = toView(m, x, y);
        const [nx, ny] = toSource(m, vx + d[0] * 0.01, vy + d[1] * 0.01);
        replace(i, [clamp(nx, 0, 1), clamp(ny, 0, 1), r], 'zone-keys');
      } else remove(i);
    });
    return el;
  }
  function remove(i) {
    picked = Math.max(0, i - 1);
    save(R.value.zones.filter((_, n) => n !== i));
  }

  function draw() {
    const { zones } = R.value;
    while (overlay.children.length > zones.length) overlay.lastChild.remove();
    while (overlay.children.length < zones.length) overlay.append(circle(overlay.children.length));
    const m = getPlace();
    const img = getImage();
    if (m && img) {
      zones.forEach(([x, y, r], i) => {
        const [vx, vy] = toView(m, x, y);
        const size = 2 * r * m[6] * img.offsetWidth;
        Object.assign(overlay.children[i].style, {
          left: `${vx * 100}%`, top: `${vy * 100}%`, width: `${size}px`, height: `${size}px`,
        });
      });
    }
    [...overlay.children].forEach((el, i) => el.classList.toggle('on', i === picked));
    if (list.dataset.n === String(zones.length)) return;
    list.dataset.n = zones.length;
    list.replaceChildren(
      ...zones.map((_, i) => h('div.zone-row', h('span', t('zones.circle', { i: i + 1 })),
        link(t('zones.remove'), () => remove(i), { 'aria-label': t('zones.remove.label', { i: i + 1 }) }))),
      zones.length < MAX ? button([icon('plus', 16), t('zones.add')], add, { class: 'small' }) : '');
  }

  return {
    overlay,
    panel,
    fresh,
    draw,
    place() {
      const i = getImage();
      if (i) Object.assign(overlay.style, { left: `${i.offsetLeft}px`, top: `${i.offsetTop}px`, width: `${i.offsetWidth}px`, height: `${i.offsetHeight}px` });
      draw();
    },
  };
}
