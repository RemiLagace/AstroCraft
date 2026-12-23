pragma Singleton
import QtQuick
import "wallpaper.js" as Frame

// Fond d'écran : écran choisi et partie de l'image gardée.
QtObject {
    property string screen: "iphone"
    property var custom: [1920, 1200]
    property real x: 0.5
    property real y: 0.5
    property real zoom: 1
    property real ratio: 1.5 // de l'image finale
    property int imageWidth: 0 // en pixels, 0 : inconnue

    readonly property var pixels: Frame.SCREENS[screen] ?? custom
    readonly property var part: Frame.part(pixels, ratio, zoom)
    readonly property var centre: Frame.centre(part, x, y)
    readonly property bool blurry: imageWidth > 0 && imageWidth * part[0] < pixels[0] * 0.8

    function moveTo(nx, ny) {
        const c = Frame.centre(part, nx, ny)
        x = c[0]
        y = c[1]
    }
    function setSide(i, value) {
        const next = custom.slice()
        next[i] = Frame.clamp(Math.round(value) || custom[i], Frame.LIMITS[0], Frame.LIMITS[1])
        custom = next
    }
    function request() { return { width: pixels[0], height: pixels[1], x: centre[0], y: centre[1], zoom: zoom } }
}
