.pragma library
// Calculs du cadre de recadrage. Le cadre est décrit par quatre marges en %, chacune de 0 à MAX.

const MAX = 0.45
const ZERO = { crop_left: 0, crop_right: 0, crop_top: 0, crop_bottom: 0 }
const HANDLES = [
    { x: -1, y: -1, name: 'nw' }, { x: 0, y: -1, name: 'n' }, { x: 1, y: -1, name: 'ne' }, { x: 1, y: 0, name: 'e' },
    { x: 1, y: 1, name: 'se' }, { x: 0, y: 1, name: 's' }, { x: -1, y: 1, name: 'sw' }, { x: -1, y: 0, name: 'w' }
]
const ASPECTS = { free: null, original: 0, '16:9': 16 / 9, '4:3': 4 / 3, '1:1': 1 }

function clamp(v, a, b) { return Math.min(Math.max(v, a), b) }
function round(v) { return Math.round(v * 10000) / 100 }
/// Arrondi de Python : une demie va au nombre pair.
function nearest(v) { return v % 1 === 0.5 ? 2 * Math.round(v / 2) : Math.round(v) }

function isCropped(r) { return Object.keys(ZERO).some(k => r[k] > 0) }
function rect(r) {
    return { l: (r.crop_left ?? 0) / 100, t: (r.crop_top ?? 0) / 100, r: 1 - (r.crop_right ?? 0) / 100, b: 1 - (r.crop_bottom ?? 0) / 100 }
}
function margins(q) {
    return {
        crop_left: round(clamp(q.l, 0, MAX)), crop_top: round(clamp(q.t, 0, MAX)),
        crop_right: round(clamp(1 - q.r, 0, MAX)), crop_bottom: round(clamp(1 - q.b, 0, MAX))
    }
}
function moved(q, dx, dy) {
    const x = clamp(dx, Math.max(-q.l, 1 - MAX - q.r), Math.min(MAX - q.l, 1 - q.r))
    const y = clamp(dy, Math.max(-q.t, 1 - MAX - q.b), Math.min(MAX - q.t, 1 - q.b))
    return { l: q.l + x, r: q.r + x, t: q.t + y, b: q.b + y }
}
/// Déplace le côté ou le coin (sx, sy) ; `k` = largeur/hauteur en fractions d'image, ou null.
function resized(q, sx, sy, dx, dy, k) {
    const out = { l: q.l, r: q.r, t: q.t, b: q.b }
    if (sx < 0) out.l = clamp(q.l + dx, 0, MAX)
    if (sx > 0) out.r = clamp(q.r + dx, 1 - MAX, 1)
    if (sy < 0) out.t = clamp(q.t + dy, 0, MAX)
    if (sy > 0) out.b = clamp(q.b + dy, 1 - MAX, 1)
    if (!k) return out
    // Bornes de taille de chaque axe, le point opposé restant fixe
    const span = (s, a, b) => {
        if (s > 0) return [1 - MAX - a, 1 - a]
        if (s < 0) return [b - MAX, b]
        const c = (a + b) / 2
        return [2 * Math.max(1 - MAX - c, c - MAX, 0), 2 * Math.min(c, 1 - c)]
    }
    const [w0, w1] = span(sx, q.l, q.r)
    const [h0, h1] = span(sy, q.t, q.b)
    const low = Math.max(w0, h0 * k)
    const high = Math.min(w1, h1 * k)
    if (low > high) return q
    const byX = out.r - out.l
    const byY = (out.b - out.t) * k
    const old = q.r - q.l
    const w = clamp(!sy ? byX : !sx ? byY : Math.abs(byX - old) > Math.abs(byY - old) ? byX : byY, low, high)
    const put = (s, a, b, size) => s > 0 ? [a, a + size] : s < 0 ? [b - size, b] : [(a + b - size) / 2, (a + b + size) / 2]
    const [l, r] = put(sx, q.l, q.r, w)
    const [t, b] = put(sy, q.t, q.b, w / k)
    return { l: l, r: r, t: t, b: b }
}
/// Le plus grand cadre centré ayant ce rapport.
function fitted(k) {
    const w = Math.min(1, k)
    const tall = w / k
    return { l: (1 - w) / 2, r: (1 + w) / 2, t: (1 - tall) / 2, b: (1 + tall) / 2 }
}

function quarterOf(a) { return Math.round(a / 90) }
function normal(a) { const v = ((a % 360) + 360) % 360; return v > 180 ? v - 360 : v }

/// Changements de recette pour un nouvel angle ; `turned` : l'image a changé d'orientation.
function rotation(recipe, angle) {
    const next = Math.round(normal(angle) * 10) / 10
    const turns = (((quarterOf(next) - quarterOf(recipe.angle)) % 4) + 4) % 4
    let l = recipe.crop_left, r = recipe.crop_right, u = recipe.crop_top, d = recipe.crop_bottom
    for (let i = 0; i < turns; i++) // le cadre tourne avec l'image
        [l, u, r, d] = [d, l, u, r]
    return { turned: turns % 2 === 1, changes: { angle: next, crop_left: l, crop_right: r, crop_top: u, crop_bottom: d } }
}
/// Retourne l'image telle qu'on la voit : l'angle et le cadre suivent.
function flip(recipe) {
    return { mirror: recipe.mirror ? 0 : 1, angle: normal(-recipe.angle), crop_left: recipe.crop_right, crop_right: recipe.crop_left }
}
/// Côté du fichier final, avec le même arrondi que le moteur.
function side(all, a, b) { return Math.max(16, all - nearest(all * a / 100) - nearest(all * b / 100)) }
