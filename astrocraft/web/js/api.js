// Accès au serveur local. Les erreurs portent un code, traduit au moment de l'affichage.
import { has, t } from './i18n.js';
import { toast } from './dom.js';

export class ApiError extends Error {
  constructor(code, params = {}) {
    super(code);
    this.code = code;
    this.params = params;
  }
}

async function request(method, path, body, raw) {
  const options = { method };
  if (raw) {
    options.body = raw;
    options.headers = { 'Content-Type': 'application/octet-stream' };
  } else if (method !== 'GET') {
    options.body = JSON.stringify(body ?? {});
    options.headers = { 'Content-Type': 'application/json' };
  }
  let response;
  try {
    response = await fetch(`api/${path}`, options);
  } catch {
    throw new ApiError('offline');
  }
  if (response.ok) return response;
  let error;
  try {
    ({ error } = await response.json());
  } catch { /* réponse sans JSON */ }
  throw new ApiError(error?.code || 'unexpected', error?.params || { detail: String(response.status) });
}

async function json(...args) {
  const response = await request(...args);
  return response.status === 204 ? null : response.json();
}

export const get = (path) => json('GET', path);
export const post = (path, body) => json('POST', path, body);
export const patch = (path, body) => json('PATCH', path, body);
export const put = (path, body) => json('PUT', path, body);
export const del = (path, body) => json('DELETE', path, body);
export const upload = (path, file) => json('POST', path, null, file);
export const image = (path, body) => request('POST', path, body);

export function errorText(error) {
  const code = error?.code;
  if (!code) {
    console.error(error);
    return t('err.unexpected', { detail: error?.message || String(error) });
  }
  // Un numéro de port n'est pas une quantité : pas de séparateur de milliers
  const { port } = error.params || {};
  if (port) error.params.port = String(port);
  return has(`err.${code}`) ? t(`err.${code}`, { detail: '', ...error.params }) : t('err.unknown', { code });
}

/** Exécute une action et affiche l'erreur s'il y en a une ; rend undefined en cas d'échec. */
export async function attempt(action) {
  try {
    return await action();
  } catch (e) {
    toast(errorText(e), { error: true });
    return undefined;
  }
}
