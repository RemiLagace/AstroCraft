pragma Singleton
import QtQuick

// « Mon mélange » : parts de chaque filtre dans le rouge, le vert et le bleu.
QtObject {
    readonly property var hues: ["red", "orange", "yellow", "green", "cyan", "blue", "magenta"]
    readonly property var stacks: Store.built.reduce((all, b) => all.concat(b.filter === "RGB" ? ["RGB.r", "RGB.g", "RGB.b"] : [b.filter]), [])
    readonly property var mixes: Store.project?.mixes ?? ({})
    readonly property var current: Recipe.value.mix || mixes[Recipe.value.base] || Store.project?.mix || ({})
    /// Course des curseurs : certaines palettes ont des parts bien au-delà de 100.
    readonly property int reach: Object.values(mixes[Recipe.value.base] || {}).some(parts => parts.some(v => Math.abs(v) > 1)) ? 4 : 1

    function choose(palette) {
        if (palette !== "CUSTOM") {
            Recipe.edit({ palette: palette })
            return
        }
        // Part de la palette affichée : même image, curseurs placés comme elle
        const now = Recipe.value.palette
        const start = mixes[now]
        Recipe.edit({ palette: "CUSTOM", base: start && now !== "MONO" ? now : null, mix: start || Store.project.mix, vivid: {} })
    }
    function part(stack, channel) { return current[stack]?.[channel] ?? 0 }
    function setPart(stack, channel, value) {
        const parts = (current[stack] || [0, 0, 0]).slice()
        parts[channel] = Math.round(value * 100) / 100
        const mix = Object.assign({}, current)
        mix[stack] = parts
        Recipe.edit({ mix: mix }, "mix-" + stack + "-" + channel)
    }
    /// Toucher la saturation d'une couleur remet l'étape « Couleurs » en marche.
    function setVivid(hue, value, key) {
        const vivid = Object.assign({}, Recipe.value.vivid)
        vivid[hue] = value
        Recipe.edit({ vivid: vivid, off: Recipe.without(["colour"]) }, key)
    }
    function clearVivid() { Recipe.edit({ vivid: {}, off: Recipe.without(["colour"]) }) }
}
