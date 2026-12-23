.pragma library
// Fond d'écran : tailles d'écran, dans le sens où l'appareil se tient, et place du cadre.
// Tous les iPhone sans bouton ont la même forme d'écran : la plus grande taille leur va à tous.

const SCREENS = {
    iphone: [1320, 2868], android: [1440, 3120], ipad: [2064, 2752], hd: [1920, 1080], uhd: [3840, 2160],
    mac: [2880, 1800], square: [1080, 1080], story: [1080, 1920], custom: null
}
const LIMITS = [64, 8192]

function clamp(v, a, b) { return Math.min(Math.max(v, a), b) }
/// Taille du cadre, en parts de l'image ; `ratio` = largeur/hauteur de l'image.
function part(pixels, ratio, zoom) {
    const k = pixels[0] / pixels[1] / ratio
    return [Math.min(1, k) / zoom, Math.min(1, 1 / k) / zoom]
}
function centre(part, x, y) {
    return [clamp(x, part[0] / 2, 1 - part[0] / 2), clamp(y, part[1] / 2, 1 - part[1] / 2)]
}
