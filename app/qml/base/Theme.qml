pragma Singleton
import QtQuick

// Couleurs et mesures. Gris charbon neutres, un seul accent chaud ; la nuit, rien que du rouge.
QtObject {
    property bool night: false
    // Donnés par la fenêtre
    property real width: 1280
    property real height: 800

    // Téléphone ou petite fenêtre : barre du bas, réglages dans un tiroir, grandes cibles
    readonly property bool compact: width < 900 || height < 520
    readonly property bool landscape: width > height
    readonly property bool rail: compact && landscape
    readonly property int tap: compact ? 44 : 36
    readonly property int gap: compact ? 16 : 28

    readonly property color bg: night ? "#000000" : "#151514"
    readonly property color panel: night ? "#0a0000" : "#1d1d1b"
    readonly property color raised: night ? "#1c0000" : "#282826"
    readonly property color hover: night ? "#2c0000" : "#32322f"
    readonly property color line: night ? "#3d0000" : "#373733"
    readonly property color lineStrong: night ? "#850000" : "#6f6d66"
    readonly property color text: night ? "#e00000" : "#ece9e3"
    readonly property color muted: night ? "#a80000" : "#aaa69c"
    readonly property color accent: night ? "#e00000" : "#e2a55a"
    readonly property color accentHover: night ? "#ff0000" : "#e6b06e"
    readonly property color accentSoft: night ? "#360000" : "#4a3a24"
    readonly property color inkOnAccent: night ? "#000000" : "#1d1408"
    readonly property color warn: night ? "#ff0000" : "#ee8a6c"
    readonly property color alert: night ? "#ff0000" : "#ffd83d" // « ! » : à corriger
    readonly property color burnt: night ? "#ff0000" : "#ff7300" // les zones toutes blanches, comme sur la photo
    readonly property color shade: "#9e000000"
    readonly property color glass: "#c8000000" // posé sur une image

    readonly property int radius: 8
}
