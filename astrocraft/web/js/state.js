// État partagé et surveillance de la tâche en cours et du télescope.
import { get, post, put, patch, attempt } from './api.js';

export const S = { closed: false, info: null, settings: {}, project: null, frames: null, job: null, rig: null, lastBuild: {} };

const listeners = new Set();
export const listen = (fn) => listeners.add(fn);
export const emit = (what, data) => listeners.forEach((fn) => fn(what, data));

export const go = (step, id = S.project?.id) => {
  location.hash = step === 'home' ? '#/' : id ? `#/p/${encodeURIComponent(id)}/${step}` : `#/s/${step}`;
};
export const projectPath = (rest = '') => `projects/${encodeURIComponent(S.project.id)}${rest}`;

// --------------------------------------------------------------- projet

export function setProject(project) {
  if (S.project?.id !== project?.id) S.frames = null;
  S.project = project;
  emit('project');
}

export async function openProject(id) {
  if (S.project?.id !== id) setProject(await get(`projects/${encodeURIComponent(id)}`));
}

export async function reloadProject() {
  if (!S.project) return;
  const id = S.project.id;
  const project = await get(`projects/${encodeURIComponent(id)}`);
  if (S.project?.id === id) setProject(project);
}

export async function loadFrames() {
  const id = S.project.id;
  const frames = await get(projectPath('/frames'));
  if (S.project?.id === id) S.frames = frames;
  return S.frames;
}

export async function patchProject(changes) {
  const id = S.project.id;
  const project = await patch(projectPath(), changes);
  if (S.project?.id === id) setProject(project);
}

export async function createProject(name) {
  const project = await post('projects', { name });
  setProject(project);
  return project;
}

export async function saveSettings(changes) {
  Object.assign(S.settings, changes);
  const saved = await attempt(() => put('settings', changes));
  if (saved) S.settings = saved;
}

// --------------------------------------------------------------- tâche longue

export const jobRunning = (kind) => S.job?.state === 'running' && (!kind || S.job.kind === kind)
  && S.job.project === S.project?.id;

let watching = false;
export async function watchJob() {
  if (watching) return;
  watching = true;
  let failures = 0;
  try {
    for (;;) {
      try {
        S.job = await get('job');
        failures = 0;
      } catch (e) {
        if (++failures > 5) throw e;
        await new Promise((r) => setTimeout(r, 1000));
        continue;
      }
      if (S.job?.state !== 'running') break;
      emit('job');
      await new Promise((r) => setTimeout(r, 500));
    }
  } catch {
    S.job = null;
  } finally {
    watching = false;
  }
  const job = S.job;
  if (job?.kind === 'build' && job.state === 'done') S.lastBuild[job.project] = job.result;
  if (job && S.project && (job.project === S.project.id || job.kind === 'catalogue')) {
    if (!['export', 'catalogue'].includes(job.kind)) S.frames = null;
    await attempt(reloadProject);
  }
  emit('jobdone', job);
}

/** Lance une tâche puis la suit ; rend true si elle a démarré. */
export async function startJob(action) {
  const started = await attempt(async () => { await action(); return true; });
  if (started) await Promise.race([watchJob(), new Promise((r) => setTimeout(r, 150))]);
  return Boolean(started);
}
export const cancelJob = () => attempt(() => post('job/cancel'));

// --------------------------------------------------------------- télescope

let rigTimer = null;
export async function pollRig() {
  if (S.closed) return;
  clearTimeout(rigTimer);
  const before = S.rig;
  let next;
  try {
    next = await get('rig');
  } catch {
    next = S.rig;
  }
  clearTimeout(rigTimer);
  S.rig = next;
  emit('rig', before);
  if (S.rig?.connected) {
    rigTimer = setTimeout(pollRig, location.hash.endsWith('/capture') ? 1000 : 3000);
  }
}
/** Commande au télescope, puis relecture immédiate de son état. */
export async function rigCommand(path, body) {
  const ok = await attempt(async () => { const r = await post(`rig/${path}`, body); return r ?? true; });
  await pollRig();
  return ok;
}
