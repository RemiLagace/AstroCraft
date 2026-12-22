// La recette en cours : modifications, annuler/rétablir, enregistrement différé.
import { S, emit, setProject } from './state.js';
import { patch, attempt } from './api.js';

export const R = { id: null, value: null, undo: [], redo: [] };
let lastKey = null;
let lastTime = 0;
let timer = null;
let saving = null;
let unsaved = false;

export function defaults(project = S.project) {
  const out = { palette: project.palettes[0] || null, mix: null, base: null, vivid: {}, zones: [], off: [], optics: 50 };
  for (const step of project.steps) {
    for (const [name, limits] of Object.entries(step.params)) if (limits) out[name] = limits[2];
  }
  return out;
}

export function loadRecipe() {
  const p = S.project;
  if (R.id === p.id) {
    if (!p.palettes.includes(R.value.palette)) R.value.palette = p.palettes[0] || null;
    return;
  }
  const value = { ...defaults(p), ...p.recipe };
  if (!p.palettes.includes(value.palette)) value.palette = p.palettes[0] || null;
  Object.assign(R, { id: p.id, value, undo: [], redo: [] });
  lastKey = null;
}

/** `key` regroupe un même geste (glisser un curseur) en une seule annulation.
    Une clé « #… » désigne un geste unique : il reste groupé aussi longtemps qu'il dure. */
export function edit(changes, key = null) {
  const now = Date.now();
  if (!key || key !== lastKey || (key[0] !== '#' && now - lastTime > 1200)) {
    R.undo.push(R.value);
    if (R.undo.length > 200) R.undo.shift();
  }
  R.redo = [];
  lastKey = key;
  lastTime = now;
  apply({ ...R.value, ...changes });
}

function apply(value) {
  R.value = value;
  unsaved = true;
  clearTimeout(timer);
  timer = setTimeout(flush, 500);
  emit('recipe');
}

export function undo() {
  if (!R.undo.length) return;
  R.redo.push(R.value);
  lastKey = null;
  apply(R.undo.pop());
}
export function redo() {
  if (!R.redo.length) return;
  R.undo.push(R.value);
  lastKey = null;
  apply(R.redo.pop());
}

/** Enregistre tout de suite ce qui ne l'est pas encore. */
export async function flush() {
  clearTimeout(timer);
  await saving;
  if (!unsaved) return;
  unsaved = false;
  const id = R.id;
  saving = attempt(async () => {
    const project = await patch(`projects/${encodeURIComponent(id)}`, { recipe: R.value });
    if (S.project?.id === id) setProject(project);
  });
  await saving;
  saving = null;
}

// Fermer l'onglet ne doit pas perdre le dernier réglage
window.addEventListener('pagehide', () => {
  if (!unsaved) return;
  fetch(`api/projects/${encodeURIComponent(R.id)}`, {
    method: 'PATCH', keepalive: true, headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ recipe: R.value }),
  });
});
