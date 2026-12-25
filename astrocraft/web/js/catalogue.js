// Réglages de l'application : comment reconnaître les étoiles, et le catalogue à télécharger pour cela.
import { attempt, del, get, post } from './api.js';
import { bytes, duration, percent, t } from './i18n.js';
import { button, dialog, h, icon, link, primary, progress } from './dom.js';
import { S, cancelJob, listen, reloadProject, saveSettings, startJob } from './state.js';

const receiving = () => S.job?.kind === 'catalogue' && S.job.state === 'running';
let open = null;

export async function openSettings() {
  S.catalogue = await attempt(() => get('catalogue'));
  if (!S.catalogue || open) return;
  const box = h('div.star-method');
  open = { box, bar: null };
  draw();
  dialog(t('settings.title'), box, { onclose: () => { open = null; } });
}

function draw() {
  const { box } = open;
  const c = S.catalogue;
  const size = bytes(c.bytes);
  const radio = (value, side) => h('label.check', h('input', {
    type: 'radio', name: 'star-method', value, checked: c.method === value, disabled: receiving(), onchange: () => choose(value),
  }), h('span', h('span', t(`starmethod.${value}`)), side && h('small.muted', ` · ${side}`), h('small.muted.help', t(`starmethod.${value}.help`))));
  open.bar = receiving() ? progress(S.job.progress, t('job.catalogue')) : null;
  open.text = h('span');
  const parts = [h('h3', t('starmethod.title')),
    h('div', { role: 'radiogroup', 'aria-label': t('starmethod.title') }, radio('shape'), radio('catalogue', !c.ready && t('catalogue.tofetch', { size }))),
    open.bar && h('div.running', open.bar, h('div.running-foot', open.text, button(t('common.cancel'), cancelJob, { class: 'small' })),
      h('small.muted', t('catalogue.meanwhile'))),
    h('small.muted', t('catalogue.credit')),
    c.ready && h('p', link(t('catalogue.remove', { size }), async () => { await attempt(() => del('catalogue')); await refresh(); })),
    h('h3', t('speed.title')),
    h('label.check', h('input', { type: 'checkbox', checked: S.settings.fast, 'aria-label': t('speed.title'), onchange: (e) => hurry(e.target.checked) }),
      h('span', h('small.muted.help', t('speed.help')))),
    S.settings.fast && h('p.note', icon('warn', 18), t('speed.warning'))];
  box.replaceChildren(...parts.filter(Boolean));
  tell();
}

function tell() {
  if (!open?.bar || !receiving()) return;
  open.bar.set(S.job.progress);
  const { code, params } = S.job.step;
  open.text.textContent = [percent(Math.floor(S.job.progress * 100) / 100), t(`step.${code}`, params),
    params.left && t('catalogue.left', { time: duration(params.left) })].filter(Boolean).join(' · ');
}

async function refresh() {
  S.catalogue = await attempt(() => get('catalogue')) || S.catalogue;
  if (S.project) await attempt(reloadProject);
  if (open) draw();
}

async function hurry(fast) {
  await saveSettings({ fast });
  await refresh();
}

async function choose(value) {
  if (value === 'shape' || S.catalogue.ready) {
    await saveSettings({ star_method: value });
    await refresh();
    return;
  }
  draw(); // tant que le catalogue n'est pas là, rien ne change
  const c = S.catalogue;
  const box = dialog(t('catalogue.ask'), h('div.quit-body',
    h('p', t('catalogue.ask.text', { size: bytes(c.bytes) })),
    c.received >= 1e6 && h('p', t('catalogue.ask.resume', { done: bytes(c.received) })),
    h('p.muted', t('catalogue.ask.wifi')),
    h('div.dialog-foot', button(t('common.cancel'), () => box.close()),
      primary(t('catalogue.accept'), async () => {
        box.close();
        if (await startJob(() => post('catalogue')) && open) draw();
      }))));
}

listen((what, job) => {
  if (what === 'job' && open) open.bar ? tell() : receiving() && draw();
  if (what === 'jobdone' && job?.kind === 'catalogue') refresh();
});
