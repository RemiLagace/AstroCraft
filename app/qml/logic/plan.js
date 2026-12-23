.pragma library
// Plan d'une séance : quels filtres, combien de photos, quelle durée.

const PRESETS = [30, 60, 120, 240]
const NARROW = ['Ha', 'OIII', 'SII']
const BROAD = ['L', 'R', 'G', 'B']
// Télescope intelligent : une caméra couleur et deux filtres, un pour chaque genre d'image
const SMART = { narrow: ['LP'], broad: ['IR'] }

function pick(rig, kind) {
    const present = names => names.filter(n => (rig.filters || []).includes(n))
    if (present(NARROW.concat(BROAD)).length)
        return present(kind === 'narrow' ? NARROW : BROAD)
    return present(SMART[kind])
}
function bothKinds(rig) { return pick(rig, 'narrow').length > 0 && pick(rig, 'broad').length > 0 }
function kindFor(rig, target, wanted) {
    if (wanted && bothKinds(rig)) return wanted
    return pick(rig, 'narrow').length && (!bothKinds(rig) || target?.filters === 'narrow') ? 'narrow' : 'broad'
}
function make(rig, kind, minutes) {
    const simulated = rig.driver === 'simulator'
    let filters = pick(rig, kind)
    if (!filters.length) filters = [rig.filter || rig.filters?.[0] || null]
    // Sur une monture altazimutale, le ciel tourne dans l'image : une longue pose file dans les coins
    const seconds = rig.mount?.altaz ? 10 : kind === 'narrow' && !simulated ? 180 : 60
    return filters.map(filter => ({
        filter: filter, exposure: seconds, count: Math.max(3, Math.round(minutes * 60 / filters.length / seconds))
    }))
}
function seconds(plan) { return plan.reduce((s, p) => s + p.count * p.exposure, 0) }
function photos(plan) { return plan.reduce((s, p) => s + p.count, 0) }
