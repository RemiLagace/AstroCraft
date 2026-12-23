import QtQuick
import QtQuick.Shapes

// Trait posé sur la photo, tracé en pixels d'écran. Pointillé : laissé tel quel.
Shape {
    id: mark
    property string path
    property bool kept: false
    property bool current: false
    property color ink: Theme.warn
    property color wash: "transparent"

    anchors.fill: parent
    preferredRendererType: Shape.CurveRenderer
    ShapePath {
        strokeColor: mark.kept ? Theme.text : mark.ink
        strokeWidth: mark.current ? 4 : 1.8
        strokeStyle: mark.kept ? ShapePath.DashLine : ShapePath.SolidLine
        dashPattern: [3, 3]
        fillColor: mark.kept ? "transparent" : mark.wash
        joinStyle: ShapePath.RoundJoin
        PathSvg { path: mark.path }
    }
}
