// Choix de la palette : la photo de l'utilisateur dans chaque palette, et le mélangeur personnalisé.
import { attempt, get } from './api.js';
import { filterLong, label, num, t } from './i18n.js';
import { h, link } from './dom.js';
import { S, projectPath } from './state.js';
import { R, edit, flush } from './recipe.js';

const HUES = ['red', 'orange', 'yellow', 'green', 'cyan', 'blue', 'magenta'];

let cache = { key: null, images: {} };
let loading = null;

/** Vignettes calculées une seule fois par pile, à la première ouverture. */
async function load() {
  const key = JSON.stringify([S.project.id, S.project.built]);
  if (cache.key === key) return cache.images;
  if (loading?.key !== key) {
    const work = (async () => {
      await flush(); // le serveur part de la recette enregistrée
      const found = await attempt(() => get(projectPath('/palettes?width=220')));
      if (found) cache = { key, images: Object.fromEntries(found.map((x) => [x.id, x.image])) };
      return cache.key === key ? cache.images : {};
    })().finally(() => { loading = null; });
    loading = { key, work };
  }
  return loading.work;
}

const stacks = () => S.project.built.flatMap((b) => (b.filter === 'RGB' ? ['RGB.r', 'RGB.g', 'RGB.b'] : [b.filter]));

/** « Mon mélange » part de la palette affichée : même image, curseurs placés comme elle. */
function fromPalette() {
  const { palette } = R.value;
  const start = S.project.mixes[palette];
  return { palette: 'CUSTOM', base: start && palette !== 'MONO' ? palette : null, mix: start || S.project.mix, vivid: {} };
}
const current = () => R.value.mix || S.project.mixes[R.value.base] || S.project.mix;
/** Course des curseurs : certaines palettes ont des parts bien au-delà de 100. */
const reach = () => (Object.values(S.project.mixes[R.value.base] || {}).flat().some((v) => Math.abs(v) > 1) ? 4 : 1);

export function palettePanel() {
  const items = S.project.palettes.map((p) => h('button.palette', {
    type: 'button', dataset: { palette: p }, 'aria-describedby': `pal-${p}`,
    onclick: () => { if (p !== R.value.palette) edit(p === 'CUSTOM' ? fromPalette() : { palette: p }); },
  }, h('span.sample'), h('strong', label('palette', p)), h('small', { id: `pal-${p}` }, t(`palette.${p}.help`))));
  const mixer = h('div.mixer');
  let shown = '';

  function refresh() {
    load().then((images) => {
      for (const b of items) {
        const src = images[b.dataset.palette];
        const box = b.querySelector('.sample');
        if (src && box.firstChild?.src !== src) box.replaceChildren(h('img', { src, alt: '' }));
        box.classList.toggle('missing', !src);
      }
    });
  }

  function drawMixer() {
    const mix = current();
    const most = reach();
    const { base } = R.value;
    mixer.replaceChildren(h('h3', t('mix.title')), h('p.muted', t('mix.help')), base ? h('p', t('mix.base', { name: label('palette', base) })) : '', ...stacks().map((f) =>
      h('fieldset', h('legend', label('stack', f) === f ? filterLong(f) : label('stack', f)), ['red', 'green', 'blue'].map((c, i) => {
        const out = h('output');
        const input = h('input', {
          type: 'range', min: -most, max: most, step: 0.05, value: mix[f]?.[i] ?? 0, dataset: { stack: f, channel: i },
          oninput: () => {
            const now = current();
            const parts = [...(now[f] || [0, 0, 0])];
            parts[i] = Number(input.value);
            edit({ mix: { ...now, [f]: parts } }, `mix-${f}-${i}`);
          },
        });
        return h('label', { class: c }, h('span', t(`mix.${c}`)), input, out);
      }))));
  }

  /** Saturation de chaque couleur de l'image finale ; y toucher remet l'étape « Couleurs » en marche. */
  const setVivid = (vivid, key) => edit({ vivid, off: R.value.off.filter((s) => s !== 'colour') }, key);
  const hues = HUES.map((c) => {
    const out = h('output');
    const input = h('input', {
      type: 'range', min: -100, max: 100, step: 1,
      oninput: () => setVivid({ ...R.value.vivid, [c]: Number(input.value) }, `vivid-${c}`),
      ondblclick: () => setVivid({ ...R.value.vivid, [c]: 0 }),
    });
    return { c, input, out, row: h('label', h('span', t(`hue.${c}`)), input, out) };
  });
  const clear = link(t('vivid.reset'), () => { setVivid({}); hues[0].input.focus(); });
  const vivid = h('div.mixer.hues', h('h3', t('param.vivid')), h('p.muted', t('param.vivid.help')),
    h('fieldset', { 'aria-label': t('param.vivid') }, hues.map((x) => x.row)), h('div', clear));

  function syncVivid() {
    for (const { c, input, out } of hues) {
      const v = R.value.vivid?.[c] ?? 0;
      if (Number(input.value) !== v) input.value = v;
      input.style.setProperty('--from', `${50 + Math.min(0, v) / 2}%`);
      input.style.setProperty('--at', `${50 + Math.max(0, v) / 2}%`);
      out.textContent = v > 0 ? `+${num(v)}` : num(v).replace('-', '−');
    }
    clear.hidden = !Object.values(R.value.vivid || {}).some(Boolean);
  }

  return {
    element: h('div', h('div.palettes', items), mixer, vivid),
    refresh,
    sync() {
      const { palette } = R.value;
      for (const b of items) b.setAttribute('aria-pressed', String(b.dataset.palette === palette));
      mixer.hidden = vivid.hidden = palette !== 'CUSTOM';
      if (mixer.hidden) return;
      syncVivid();
      const key = [R.value.base, reach(), ...stacks()].join();
      if (key !== shown) { shown = key; drawMixer(); }
      const mix = current();
      const half = 50 / reach();
      for (const input of mixer.querySelectorAll('input')) {
        const v = mix[input.dataset.stack]?.[input.dataset.channel] ?? 0;
        if (Number(input.value) !== v) input.value = v;
        input.style.setProperty('--from', `${50 + Math.min(0, v) * half}%`);
        input.style.setProperty('--at', `${50 + Math.max(0, v) * half}%`);
        input.nextSibling.textContent = num(Math.round(v * 100)).replace('-', '−');
      }
    },
  };
}
