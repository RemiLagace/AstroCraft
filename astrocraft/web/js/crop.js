// Outil de recadrage : cadre à poignées posé sur l'aperçu, angle fin et quarts de tour.
// Le cadre est décrit par quatre marges en % (crop_left…), chacune de 0 à MAX.
import { num, t } from './i18n.js';
import { edit, R } from './recipe.js';
import { button, h, icon, segmented } from './dom.js';

const MAX = 0.45;
const HANDLES = [[-1, -1], [0, -1], [1, -1], [1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0]];
const NAMES = { '-1,-1': 'nw', '0,-1': 'n', '1,-1': 'ne', '1,0': 'e', '1,1': 'se', '0,1': 's', '-1,1': 'sw', '-1,0': 'w' };
const ASPECTS = { free: null, original: 0, '16:9': 16 / 9, '4:3': 4 / 3, '1:1': 1 };

const choice = { aspect: 'free', portrait: false }; // gardé quand on change de langue ou d'écran
let gesture = 0;

const clamp = (v, a, b) => Math.min(Math.max(v, a), b);
/** Arrondi de Python : une demie va au nombre pair. */
const nearest = (v) => (v % 1 === 0.5 ? 2 * Math.round(v / 2) : Math.round(v));
const round = (v) => Math.round(v * 10000) / 100;

export const ZERO = { crop_left: 0, crop_right: 0, crop_top: 0, crop_bottom: 0 };
export const isCropped = (r) => Object.keys(ZERO).some((k) => r[k] > 0);

const rect = () => ({
  l: R.value.crop_left / 100, t: R.value.crop_top / 100,
  r: 1 - R.value.crop_right / 100, b: 1 - R.value.crop_bottom / 100,
});
const margins = (q) => ({
  crop_left: round(clamp(q.l, 0, MAX)), crop_top: round(clamp(q.t, 0, MAX)),
  crop_right: round(clamp(1 - q.r, 0, MAX)), crop_bottom: round(clamp(1 - q.b, 0, MAX)),
});

function moved(q, dx, dy) {
  const x = clamp(dx, Math.max(-q.l, 1 - MAX - q.r), Math.min(MAX - q.l, 1 - q.r));
  const y = clamp(dy, Math.max(-q.t, 1 - MAX - q.b), Math.min(MAX - q.t, 1 - q.b));
  return { l: q.l + x, r: q.r + x, t: q.t + y, b: q.b + y };
}

/** Déplace le côté ou le coin (sx, sy) ; `k` = rapport largeur/hauteur en fractions d'image, ou null. */
function resized(q, [sx, sy], dx, dy, k) {
  const out = { ...q };
  if (sx < 0) out.l = clamp(q.l + dx, 0, MAX);
  if (sx > 0) out.r = clamp(q.r + dx, 1 - MAX, 1);
  if (sy < 0) out.t = clamp(q.t + dy, 0, MAX);
  if (sy > 0) out.b = clamp(q.b + dy, 1 - MAX, 1);
  if (!k) return out;
  // Bornes de taille de chaque axe, le point opposé restant fixe
  const span = (s, a, b) => {
    if (s > 0) return [1 - MAX - a, 1 - a];
    if (s < 0) return [b - MAX, b];
    const c = (a + b) / 2;
    return [2 * Math.max(1 - MAX - c, c - MAX, 0), 2 * Math.min(c, 1 - c)];
  };
  const [w0, w1] = span(sx, q.l, q.r);
  const [h0, h1] = span(sy, q.t, q.b);
  const low = Math.max(w0, h0 * k);
  const high = Math.min(w1, h1 * k);
  if (low > high) return q;
  const byX = out.r - out.l;
  const byY = (out.b - out.t) * k;
  const old = q.r - q.l;
  const w = clamp(!sy ? byX : !sx ? byY : Math.abs(byX - old) > Math.abs(byY - old) ? byX : byY, low, high);
  const put = (s, a, b, size) => (s > 0 ? [a, a + size] : s < 0 ? [b - size, b] : [(a + b - size) / 2, (a + b + size) / 2]);
  const [l, r] = put(sx, q.l, q.r, w);
  const [top, bottom] = put(sy, q.t, q.b, w / k);
  return { l, r, t: top, b: bottom };
}

/** Le plus grand cadre centré ayant ce rapport. */
function fitted(k) {
  const w = Math.min(1, k);
  const tall = w / k;
  return { l: (1 - w) / 2, r: (1 + w) / 2, t: (1 - tall) / 2, b: (1 + tall) / 2 };
}

const quarterOf = (a) => Math.round(a / 90);
const normal = (a) => { const v = ((a % 360) + 360) % 360; return v > 180 ? v - 360 : v; };

function setAngle(angle, key) {
  const next = Math.round(normal(angle) * 10) / 10;
  let turns = (((quarterOf(next) - quarterOf(R.value.angle)) % 4) + 4) % 4;
  let { crop_left: l, crop_right: r, crop_top: u, crop_bottom: d } = R.value;
  if (turns % 2) choice.portrait = !choice.portrait;
  for (; turns > 0; turns--) [l, u, r, d] = [d, l, u, r]; // le cadre tourne avec l'image
  edit({ angle: next, crop_left: l, crop_right: r, crop_top: u, crop_bottom: d }, key);
}

/** Retourne l'image telle qu'on la voit : l'angle et le cadre suivent. */
function flip() {
  const { mirror, angle, crop_left: l, crop_right: r } = R.value;
  edit({ mirror: mirror ? 0 : 1, angle: normal(-angle), crop_left: r, crop_right: l });
}

/** `getImage` rend l'<img> de l'aperçu non recadré ; `getSize`, sa taille réelle en pixels. */
export function cropTool(getImage, getSize) {
  const pixels = h('output.crop-size', { 'aria-label': t('crop.size') });
  const hole = h('div.hole');
  const frame = h('div.crop-frame', { tabindex: 0, role: 'group', 'aria-label': t('crop.frame') },
    ['v1', 'v2', 'h1', 'h2'].map((c) => h('i', { class: c })),
    HANDLES.map((dir) => h('button.handle', {
      type: 'button', class: NAMES[dir], 'aria-label': t(`crop.handle.${NAMES[dir]}`), dataset: { dir: dir.join() },
    })));
  const overlay = h('div.crop', h('div.crop-shade', hole), frame);

  const size = () => { const i = getImage(); return i?.naturalWidth ? [i.naturalWidth, i.naturalHeight] : [3, 2]; };
  /** Rapport choisi, converti en fractions d'image. */
  function ratio() {
    const [w, tall] = size();
    let a = ASPECTS[choice.aspect];
    if (a === null) return null;
    if (a === 0) a = Math.max(w / tall, tall / w);
    return ((choice.portrait ? 1 / a : a) * tall) / w;
  }

  frame.addEventListener('pointerdown', (e) => {
    if (e.button) return;
    const dir = e.target.dataset.dir?.split(',').map(Number);
    const box = overlay.getBoundingClientRect();
    const from = rect();
    const key = `#crop${++gesture}`;
    e.preventDefault();
    e.target.focus({ preventScroll: true });
    frame.setPointerCapture(e.pointerId);
    const move = (m) => {
      const dx = (m.clientX - e.clientX) / box.width;
      const dy = (m.clientY - e.clientY) / box.height;
      edit(margins(dir ? resized(from, dir, dx, dy, ratio()) : moved(from, dx, dy)), key);
    };
    const end = () => frame.removeEventListener('pointermove', move);
    frame.addEventListener('pointermove', move);
    frame.addEventListener('pointerup', end, { once: true });
    frame.addEventListener('pointercancel', end, { once: true });
  });
  frame.addEventListener('keydown', (e) => {
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    const by = e.shiftKey ? 0.05 : 0.01;
    const dir = e.target.dataset.dir?.split(',').map(Number);
    edit(margins(dir ? resized(rect(), dir, d[0] * by, d[1] * by, ratio()) : moved(rect(), d[0] * by, d[1] * by)), 'crop-keys');
  });

  // ------------------------------------------------- panneau de réglages

  const applyAspect = () => { const k = ratio(); if (k) edit(margins(fitted(k))); };
  const aspects = h('div.aspects');
  let portrait = choice.portrait;
  function drawAspects() {
    portrait = choice.portrait;
    aspects.replaceChildren(
      segmented(t('crop.aspect'), Object.keys(ASPECTS).map((a) => ({ value: a, label: ASPECTS[a] ? a : t(`crop.${a}`) })), choice.aspect, (a) => {
        const [w, tall] = size();
        if (choice.aspect === 'free') choice.portrait = tall > w;
        choice.aspect = a;
        drawAspects();
        aspects.querySelector('input:checked').focus();
        applyAspect();
      }),
      choice.aspect !== 'free' && choice.aspect !== '1:1' ? segmented(t('crop.orientation'), [
        { value: false, label: t('crop.landscape') }, { value: true, label: t('crop.portrait') },
      ], choice.portrait, (v) => { choice.portrait = v; portrait = v; applyAspect(); }) : '');
  }
  drawAspects();

  const id = 'crop-angle';
  const slider = h('input', {
    type: 'range', id, min: -44.9, max: 44.9, step: 0.1, 'aria-describedby': `${id}-h`,
    oninput: () => setAngle(quarterOf(R.value.angle) * 90 + Number(slider.value), 'angle'),
    ondblclick: () => setAngle(quarterOf(R.value.angle) * 90),
  });
  const exact = h('input', {
    type: 'number', min: -180, max: 180, step: 0.1, 'aria-label': t('crop.exact'),
    onchange: () => {
      if (exact.value !== '' && Number.isFinite(Number(exact.value))) setAngle(clamp(Number(exact.value), -180, 180));
      exact.value = R.value.angle;
    },
  });
  const mirror = button(t('param.mirror'), flip, { class: 'small', title: t('param.mirror.help') });
  const panel = [
    h('div.field', h('div.field-head', h('label', { for: id }, t('param.angle')), h('span.exact', exact, '°')), slider,
      h('div.turns', button([icon('undo', 17), t('crop.turnleft')], () => setAngle(R.value.angle - 90), { class: 'small', 'aria-label': t('crop.turnleft.label') }),
        button([icon('redo', 17), t('crop.turnright')], () => setAngle(R.value.angle + 90), { class: 'small', 'aria-label': t('crop.turnright.label') }), mirror),
      h('p.muted', { id: `${id}-h` }, t('param.angle.help'))),
    h('div.field', h('div.field-head', h('span', t('crop.size')), pixels)),
    h('div.field', h('div.field-head', h('span', t('crop.aspect'))), aspects, h('p.muted', t('crop.frame.help'))),
    button([icon('reset', 17), t('crop.reset')], () => {
      Object.assign(choice, { aspect: 'free', portrait: false });
      drawAspects();
      edit({ ...ZERO, angle: 0, mirror: 0 });
    }, { class: 'small', 'aria-label': t('crop.turnleft.label') }),
  ];

  return {
    overlay,
    panel,
    place() {
      const i = getImage();
      if (i) Object.assign(overlay.style, { left: `${i.offsetLeft}px`, top: `${i.offsetTop}px`, width: `${i.offsetWidth}px`, height: `${i.offsetHeight}px` });
    },
    sync() {
      const q = rect();
      const at = { left: `${q.l * 100}%`, top: `${q.t * 100}%`, width: `${(q.r - q.l) * 100}%`, height: `${(q.b - q.t) * 100}%` };
      Object.assign(hole.style, at);
      Object.assign(frame.style, at);
      const full = getSize();
      const v = R.value;
      // Même arrondi que le serveur : le nombre affiché est celui du fichier final
      const left = (all, a, b) => Math.max(16, all - nearest((all * a) / 100) - nearest((all * b) / 100));
      pixels.textContent = full ? t('crop.pixels', {
        width: num(left(full[0], v.crop_left, v.crop_right)), height: num(left(full[1], v.crop_top, v.crop_bottom)),
      }) : '–';
      mirror.setAttribute('aria-pressed', String(Boolean(R.value.mirror)));
      const a = R.value.angle;
      const tilt = Math.round((a - quarterOf(a) * 90) * 10) / 10;
      if (Number(slider.value) !== tilt) slider.value = tilt;
      const part = (v) => `${((v + 44.9) / 89.8) * 100}%`;
      slider.style.setProperty('--from', part(Math.min(0, tilt)));
      slider.style.setProperty('--at', part(Math.max(0, tilt)));
      if (document.activeElement !== exact) exact.value = a;
      if (portrait !== choice.portrait) drawAspects();
    },
  };
}
