.pragma library
// Cercles qui protègent les objets, enregistrés dans le repère de l'image d'origine.
// `m` : correspondance du moteur, aperçu → origine (6 nombres), puis largeur de l'origine en largeurs d'aperçu.

const MAX = 12

function clamp(v, a, b) { return Math.min(Math.max(v, a), b) }
function toSource(m, x, y) { return [m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]] }
function toView(m, x, y) {
    const k = m[0] * m[4] - m[1] * m[3]
    return [(m[4] * (x - m[2]) - m[1] * (y - m[5])) / k, (m[0] * (y - m[5]) - m[3] * (x - m[2])) / k]
}
/// Petit cercle là où l'image est touchée ; `size` : son rayon, en part de ce qui est affiché.
function touched(m, x, y, size) {
    const [u, v] = toSource(m, x, y)
    return resized([clamp(u, 0, 1), clamp(v, 0, 1)], size / m[6])
}
/// Nouveau cercle au milieu de ce qui est affiché.
function fresh(m) {
    if (!m) return [0.5, 0.5, 0.15]
    const [x, y] = toSource(m, 0.5, 0.5)
    return [clamp(x, 0, 1), clamp(y, 0, 1), 0.18 / m[6]]
}
function moved(m, zone, vx, vy) {
    const [x, y] = toSource(m, vx, vy)
    return [clamp(x, 0, 1), clamp(y, 0, 1), zone[2]]
}
function resized(zone, r) { return [zone[0], zone[1], clamp(r, 0.01, 1)] }
