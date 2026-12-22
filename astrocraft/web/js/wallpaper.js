// Fond d'écran : une taille d'écran, et un cadre à glisser sur l'image pour choisir ce qu'on garde.
import { num, t } from './i18n.js';
import { h } from './dom.js';

// En pixels, dans le sens où l'appareil se tient. Tous les iPhone sans bouton ont la même forme
// d'écran : la plus grande taille leur va à tous.
const SCREENS = {
  iphone: [1320, 2868], android: [1440, 3120], ipad: [2064, 2752], hd: [1920, 1080], uhd: [3840, 2160],
  mac: [2880, 1800], square: [1080, 1080], story: [1080, 1920], custom: null,
};
const LIMITS = [64, 8192];
const clamp = (v, a, b) => Math.min(Math.max(v, a), b);
const chosen = { id: 'iphone', custom: [1920, 1200], x: 0.5, y: 0.5, zoom: 1 }; // gardé d'un écran à l'autre

const pixels = () => SCREENS[chosen.id] || chosen.custom;
export const screen = () => {
  const [width, height] = pixels();
  return { width, height, x: chosen.x, y: chosen.y, zoom: chosen.zoom };
};

/** `getImage` rend l'<img> affichée ; `getSize`, la taille réelle de l'image finale. */
export function wallpaperTool(getImage, getSize) {
  const hole = h('div.hole');
  const frame = h('div.crop-frame', { tabindex: 0, role: 'group', 'aria-label': t('screen.frame') });
  const overlay = h('div.crop', h('div.crop-shade', hole), frame);
  const note = h('p.muted');

  const ratio = () => { const s = getSize(); const i = getImage(); return s ? s[0] / s[1] : i.naturalWidth / i.naturalHeight; };
  /** Taille du cadre, en parts de l'image. */
  function part() {
    const [w, tall] = pixels();
    const k = w / tall / ratio();
    return [Math.min(1, k) / chosen.zoom, Math.min(1, 1 / k) / chosen.zoom];
  }
  function moveTo(x, y) {
    const [w, tall] = part();
    chosen.x = clamp(x, w / 2, 1 - w / 2);
    chosen.y = clamp(y, tall / 2, 1 - tall / 2);
    place();
  }

  function place() {
    const img = getImage();
    if (!img?.naturalWidth) return;
    // L'image est centrée dans sa boîte, sans la remplir tout à fait
    const k = Math.min(img.offsetWidth / img.naturalWidth, img.offsetHeight / img.naturalHeight);
    const [iw, ih] = [img.naturalWidth * k, img.naturalHeight * k];
    Object.assign(overlay.style, {
      left: `${img.offsetLeft + (img.offsetWidth - iw) / 2}px`, top: `${img.offsetTop + (img.offsetHeight - ih) / 2}px`,
      width: `${iw}px`, height: `${ih}px`,
    });
    const [w, tall] = part();
    chosen.x = clamp(chosen.x, w / 2, 1 - w / 2);
    chosen.y = clamp(chosen.y, tall / 2, 1 - tall / 2);
    const at = { left: `${(chosen.x - w / 2) * 100}%`, top: `${(chosen.y - tall / 2) * 100}%`, width: `${w * 100}%`, height: `${tall * 100}%` };
    Object.assign(hole.style, at);
    Object.assign(frame.style, at);
    const size = getSize();
    const small = size && size[0] * w < pixels()[0] * 0.8;
    note.textContent = small ? t('screen.small') : t(chosen.id === 'iphone' ? 'screen.iphone.help' : 'screen.drag');
    zoom.style.setProperty('--at', `${((chosen.zoom - 1) / 4) * 100}%`);
  }

  frame.addEventListener('pointerdown', (e) => {
    if (e.button) return;
    e.preventDefault();
    frame.focus({ preventScroll: true });
    frame.setPointerCapture(e.pointerId);
    const box = overlay.getBoundingClientRect();
    const { x, y } = chosen;
    const move = (m) => moveTo(x + (m.clientX - e.clientX) / box.width, y + (m.clientY - e.clientY) / box.height);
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
    moveTo(chosen.x + d[0] * by, chosen.y + d[1] * by);
  });

  const side = (i) => {
    const input = h('input', {
      type: 'number', min: LIMITS[0], max: LIMITS[1], step: 1, value: chosen.custom[i], 'aria-label': t(i ? 'screen.height' : 'screen.width'),
      onchange: () => {
        chosen.custom[i] = clamp(Math.round(Number(input.value)) || chosen.custom[i], ...LIMITS);
        input.value = chosen.custom[i];
        place();
      },
    });
    return input;
  };
  const custom = h('div.screen-custom', side(0), '×', side(1), t('screen.pixels'));
  const pick = h('select', { 'aria-label': t('format.screen'), onchange: () => { chosen.id = pick.value; custom.hidden = pick.value !== 'custom'; place(); } },
    Object.entries(SCREENS).map(([id, size]) => h('option', { value: id, selected: id === chosen.id },
      size ? `${t(`screen.${id}`)} – ${num(size[0])} × ${num(size[1])}` : t(`screen.${id}`))));
  custom.hidden = chosen.id !== 'custom';
  const zoom = h('input', { type: 'range', min: 1, max: 5, step: 0.05, value: chosen.zoom, oninput: () => { chosen.zoom = Number(zoom.value); place(); } });
  const panel = h('div.screen-panel', pick, custom, h('label', h('span', t('screen.zoom')), zoom), note);

  return { overlay, panel, place };
}
