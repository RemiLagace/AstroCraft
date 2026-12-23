// Petits outils DOM. Aucun innerHTML : les noms de fichiers viennent du disque.
import { t } from './i18n.js';

/** Ajoute des enfants en ignorant null, undefined et false. */
export const put = (el, ...children) =>
  el.append(...children.flat(4).filter((c) => c !== null && c !== undefined && c !== false));

/** h('div.card.big', {onclick, 'aria-label': …}, enfant, 'texte', [liste], null) */
export function h(tag, props, ...children) {
  if (props instanceof Node || typeof props === 'string' || Array.isArray(props)) {
    children.unshift(props);
    props = null;
  }
  const [name, ...classes] = tag.split('.');
  const el = document.createElement(name || 'div');
  if (classes.length) el.className = classes.join(' ');
  for (const [k, v] of Object.entries(props || {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = `${el.className} ${v}`.trim();
    else if (k === 'style') Object.assign(el.style, v);
    else if (k === 'dataset') Object.assign(el.dataset, v);
    else if (k === 'value') el.value = v;
    else if (k === 'checked' || k === 'disabled' || k === 'selected') el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  put(el, children);
  // Un <select> ne connaît sa valeur qu'une fois rempli
  if (name === 'select' && props?.value !== undefined) el.value = props.value ?? '';
  return el;
}

const NS = 'http://www.w3.org/2000/svg';
export function svg(tag, attrs = {}, ...children) {
  const el = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
  el.append(...children);
  return el;
}

const ICONS = {
  folder: 'M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
  drive: 'M5 5h14l2 9v5H3v-5zM3 14h18M17 16.5h.01',
  telescope: 'M3 13.5 16.5 6l2.5 4.5L5.5 18zM16.5 6l2-1.2 2.6 4.6L19 10.5M11 15l-3 6M11.5 14.7 16 21M11 15v6',
  simulator: 'M3 5h18v11H3zM8 20h8M12 16v4M8 11.5l1.5-1.5M14.5 8.5h.01M12 12h.01M16 12.5h.01',
  archive: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 2.500 4 5.500 4 9s-1 6.500-4 9c-3-2.500-4-5.500-4-9s1-6.500 4-9',
  gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM10.1 5.1L10.4 2.5L13.6 2.5L13.9 5.1L15.5 5.7L17.5 4.2L19.8 6.5L18.3 8.5L18.9 10.1L21.5 10.4L21.5 13.6L18.9 13.9L18.3 15.5L19.8 17.5L17.5 19.8L15.5 18.3L13.9 18.9L13.6 21.5L10.4 21.5L10.1 18.9L8.5 18.3L6.5 19.8L4.2 17.5L5.7 15.5L5.1 13.9L2.5 13.6L2.5 10.4L5.1 10.1L5.7 8.5L4.2 6.5L6.5 4.2L8.5 5.7z',
  moon: 'M20 14.5A8.5 8.5 0 1 1 9.5 4a7 7 0 0 0 10.5 10.500z',
  eye: 'M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
  undo: 'M8 5 4 9l4 4M4 9h10a5.5 5.5 0 0 1 0 11h-3',
  redo: 'm16 5 4 4-4 4M20 9H10a5.5 5.5 0 0 0 0 11h3',
  compare: 'M12 3v18M4 6h5M4 18h5M4 6v12M15 6h5v12h-5M4 6',
  loupe: 'M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5 21 21M10.5 8v5M8 10.500h5',
  stop: 'M8.3 3h7.400L21 8.300v7.400L15.7 21H8.300L3 15.700V8.300zM9 9h6v6H9z',
  check: 'm4.5 12.5 5 5 10-11',
  close: 'M6 6l12 12M18 6 6 18',
  left: 'm14.5 5-7 7 7 7',
  right: 'm9.5 5 7 7-7 7',
  up: 'M12 20V5M5.5 11.5 12 5l6.5 6.5',
  download: 'M12 4v11M7 10.500l5 5 5-5M4 20h16',
  open: 'M14 4h6v6M20 4l-9 9M10 5H4v15h15v-6',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4',
  pencil: 'm4 20 1-4L16 5l3 3L8 19z',
  warn: 'M12 4 2.5 20h19zM12 10v4.500M12 17.300h.01',
  plus: 'M12 5v14M5 12h14',
  power: 'M12 3.500v8M7.200 6.500a7.500 7.500 0 1 0 9.600 0',
  minus: 'M5 12h14',
  reset: 'M5 5v5h5M5.5 10a7.5 7.5 0 1 1-.8 5',
};
export function icon(name, size = 20) {
  return svg('svg', {
    viewBox: '0 0 24 24', width: size, height: size, fill: 'none', stroke: 'currentColor',
    'stroke-width': 1.6, 'stroke-linecap': 'round', 'stroke-linejoin': 'round',
    'aria-hidden': 'true', class: 'icon',
  }, svg('path', { d: ICONS[name] }));
}

export const primary = (label, onclick, props = {}) =>
  h('button.btn.primary', { type: 'button', onclick, ...props }, label);
export const button = (label, onclick, props = {}) =>
  h('button.btn', { type: 'button', onclick, ...props }, label);
export const link = (label, onclick, props = {}) =>
  h('button.link', { type: 'button', onclick, ...props }, label);
export const iconButton = (name, label, onclick, props = {}) =>
  h('button.icon-btn', { type: 'button', onclick, 'aria-label': label, title: label, ...props }, icon(name));

let serial = 0;
export const uid = () => `u${++serial}`;

/** Choix exclusif : options = [{value, label, title}] */
export function segmented(label, options, value, onchange) {
  const name = uid();
  return h('fieldset.segmented', h('legend.sr', label), options.map((o) => h('label', { title: o.title },
    h('input', { type: 'radio', name, checked: o.value === value, onchange: () => onchange(o.value) }),
    h('span', o.label))));
}

export function toggle(label, on, onchange, props = {}) {
  return h('button.switch', {
    type: 'button', role: 'switch', 'aria-checked': String(on), 'aria-label': label, title: label,
    onclick: () => onchange(!on), ...props,
  }, h('i'));
}

export function progress(value, label) {
  const bar = h('i');
  const el = h('div.progress', { role: 'progressbar', 'aria-label': label, 'aria-valuemin': 0, 'aria-valuemax': 100 }, bar);
  el.set = (v) => {
    bar.style.transform = `scaleX(${Math.min(Math.max(v, 0), 1)})`;
    el.setAttribute('aria-valuenow', Math.round(v * 100));
  };
  el.set(value);
  return el;
}

export const details = (summary, open, ontoggle, ...children) =>
  h('details.more', { open, ontoggle: (e) => ontoggle?.(e.target.open) },
    h('summary', summary), h('div.more-body', ...children));

/** Écran sans contenu : une phrase et une action. */
export const empty = (title, text, action) =>
  h('div.empty', h('h1', title), h('p', text), action);

export function dialog(title, body, { wide = false, onclose, className } = {}) {
  const id = uid();
  const el = h('dialog', { 'aria-labelledby': id, class: `${wide ? 'wide' : ''} ${className || ''}` },
    h('div.dialog-head', h('h2', { id }, title), iconButton('close', t('common.close'), () => el.close())),
    body);
  el.addEventListener('close', () => { placeToasts(); el.remove(); onclose?.(); });
  el.addEventListener('click', (e) => { if (e.target === el) el.close(); });
  document.body.append(el);
  el.showModal();
  return el;
}

/** Une fenêtre ouverte et son voile passent devant toute la page : les messages vont donc dedans. */
function placeToasts() {
  const box = document.getElementById('toasts');
  const host = [...document.querySelectorAll('dialog[open]')].pop() ?? document.body;
  if (box.parentElement !== host) host.append(box);
  return box;
}

export function toast(text, { error = false, action } = {}) {
  const box = placeToasts();
  const el = h('div.toast', { role: error ? 'alert' : 'status', class: error ? 'error' : '' },
    h('span', text),
    action && link(action.label, () => { el.remove(); action.run(); }),
    iconButton('close', t('common.close'), () => el.remove()));
  while (box.children.length > 2) box.firstChild.remove();
  box.append(el);
  if (!action) setTimeout(() => el.remove(), error ? 12000 : 5000);
}

export function announce(text) {
  const live = document.getElementById('live');
  if (live.textContent !== text) live.textContent = text;
}
