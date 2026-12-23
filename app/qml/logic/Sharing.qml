pragma Singleton
import QtQuick

// Formats cochés, gardés d'un écran à l'autre.
QtObject {
    readonly property var formats: ["share", "screen", "jpeg", "png", "tiff"]
    property var chosen: ["share", "jpeg"]
    readonly property bool framing: chosen.includes("screen")

    function set(format, on) { chosen = formats.filter(f => f === format ? on : chosen.includes(f)) }
    function save() {
        return Recipe.flush().then(() => Store.startJob(Net.post(Store.path("/export"), { formats: chosen, screen: Wallpaper.request() })))
    }
}
