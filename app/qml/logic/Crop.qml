pragma Singleton
import QtQuick
import "crop.js" as Math2

// Recadrage : le format choisi, gardé d'un écran à l'autre, et les gestes qui changent la recette.
QtObject {
    id: crop
    property string aspect: "free"
    property bool portrait: false
    property size image: Qt.size(3, 2) // aperçu non recadré

    /// Format choisi, en fractions d'image, ou null.
    function ratio() {
        let a = Math2.ASPECTS[aspect]
        if (a === null)
            return null
        const w = image.width, tall = image.height
        if (a === 0)
            a = Math.max(w / tall, tall / w)
        return (portrait ? 1 / a : a) * tall / w
    }
    function chooseAspect(next) {
        if (aspect === "free")
            portrait = image.height > image.width
        aspect = next
        fit()
    }
    function fit() {
        const k = ratio()
        if (k)
            Recipe.edit(Math2.margins(Math2.fitted(k)))
    }
    function setAngle(angle, key) {
        const { turned, changes } = Math2.rotation(Recipe.value, angle)
        if (turned)
            portrait = !portrait
        Recipe.edit(changes, key)
    }
    function reset() {
        aspect = "free"
        portrait = false
        Recipe.edit(Object.assign({ angle: 0, mirror: 0 }, Math2.ZERO))
    }
    function drag(from, handle, dx, dy, key) {
        const q = handle ? Math2.resized(from, handle.x, handle.y, dx, dy, ratio()) : Math2.moved(from, dx, dy)
        Recipe.edit(Math2.margins(q), key)
    }
}
