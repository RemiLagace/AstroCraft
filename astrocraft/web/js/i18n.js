// Traductions. Ajouter une langue = ajouter locales/<code>.json ; rien d'autre à changer.
const FALLBACK = 'en';
const tables = {};
let lang = FALLBACK;
let plural = new Intl.PluralRules(lang);

async function load(code) {
  if (!tables[code]) {
    const r = await fetch(`locales/${encodeURIComponent(code)}.json`);
    if (!r.ok) throw new Error(`locale ${code}: ${r.status}`);
    tables[code] = await r.json();
  }
}

export async function setLanguage(code) {
  await load(FALLBACK);
  try {
    await load(code);
    lang = code;
  } catch {
    lang = FALLBACK;
  }
  plural = new Intl.PluralRules(lang);
  document.documentElement.lang = lang;
}

/** Langue réglée, sinon celle du navigateur, sinon l'anglais. */
export function chooseLanguage(setting, available) {
  const wanted = [setting, ...(navigator.languages || [navigator.language])].filter(Boolean);
  for (const w of wanted) {
    const base = w.toLowerCase().split('-')[0];
    const found = available.find((c) => c.toLowerCase() === w.toLowerCase())
      || available.find((c) => c.toLowerCase().split('-')[0] === base);
    if (found) return found;
  }
  return FALLBACK;
}

export const language = () => lang;
const raw = (key) => tables[lang]?.[key] ?? tables[FALLBACK]?.[key];
export const has = (key) => raw(key) !== undefined;

function show(value) {
  if (typeof value === 'number') return num(value, Number.isInteger(value) ? 0 : 1);
  if (Array.isArray(value)) return list(value);
  return String(value ?? '');
}

export function t(key, params = {}) {
  const text = raw(key);
  if (text === undefined) {
    console.warn(`missing translation: ${key}`);
    return key;
  }
  return text.replace(/\{(\w+)\}/g, (all, name) => (name in params ? show(params[name]) : all));
}

/** Pluriel : clé.one / clé.other, avec {n}. */
export function tn(key, n, params = {}) {
  const form = `${key}.${plural.select(n)}`;
  return t(has(form) ? form : `${key}.other`, { n, ...params });
}

/** Traduit un code reçu du serveur ; un code inconnu reste lisible. */
export const label = (prefix, code) => (has(`${prefix}.${code}`) ? t(`${prefix}.${code}`) : String(code ?? ''));

export const num = (v, digits = 0) =>
  new Intl.NumberFormat(lang, { maximumFractionDigits: digits }).format(v);
export const list = (items) =>
  new Intl.ListFormat(lang, { type: 'conjunction' }).format(items.map(String));

const unit = (v, name, digits = 0) => new Intl.NumberFormat(lang, {
  style: 'unit', unit: name, unitDisplay: 'short', maximumFractionDigits: digits,
}).format(v);

export function duration(seconds) {
  const s = Math.round(seconds || 0);
  if (s < 90) return unit(s, 'second');
  const minutes = Math.round(s / 60);
  if (minutes < 60) return unit(minutes, 'minute');
  const rest = minutes % 60;
  return unit(Math.floor(minutes / 60), 'hour') + (rest ? ` ${unit(rest, 'minute')}` : '');
}
export const exposure = (s) => unit(s, 'second', s < 10 ? 2 : 0);
export const degrees = (v) => `${num(v)}°`;
export const percent = (v) => new Intl.NumberFormat(lang, { style: 'percent' }).format(v);

export function bytes(n) {
  if (n < 1e6) return unit(Math.max(1, Math.round(n / 1e3)), 'kilobyte');
  return n < 1e9 ? unit(n / 1e6, 'megabyte', n < 1e7 ? 1 : 0) : unit(n / 1e9, 'gigabyte', 1);
}

export function date(value, withTime = true) {
  // Secondes Unix, ou texte ISO (les en-têtes FITS sont en temps universel, sans le « Z »)
  let d;
  if (typeof value === 'number') d = new Date(value * 1000);
  else d = new Date(/[zZ]|[+-]\d\d:?\d\d$/.test(value) ? value : `${value}Z`);
  if (Number.isNaN(d.getTime())) return '';
  return new Intl.DateTimeFormat(lang, withTime
    ? { dateStyle: 'medium', timeStyle: 'short' } : { dateStyle: 'long' }).format(d);
}
export const clock = (d) => new Intl.DateTimeFormat(lang, { timeStyle: 'short' }).format(d);

/** « Ha (hydrogène) » ; un filtre inconnu garde son nom. */
export const filterLong = (f) => (has(`filter.${f}`) ? t(`filter.${f}`) : f);
