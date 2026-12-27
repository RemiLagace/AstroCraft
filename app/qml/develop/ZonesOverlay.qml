pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Shapes
import "../logic/zones.js" as Zones

// Cercles posés sur les objets à protéger ou à garder.
Item {
    id: overlay
    property int picked: 0
    property int gesture: 0

    Repeater {
        model: Dev.circles.length

        Item {
            id: circle
            required property int index
            readonly property var zone: Dev.circles[index] ?? [0.5, 0.5, 0.1]
            readonly property var centre: Dev.place ? Zones.toView(Dev.place, zone[0], zone[1]) : [0.5, 0.5]
            readonly property bool on: overlay.picked === index
            property var from

            width: 2 * zone[2] * (Dev.place?.[6] ?? 1) * overlay.width
            height: width
            x: centre[0] * overlay.width - width / 2
            y: centre[1] * overlay.height - height / 2
            visible: Dev.place !== null
            activeFocusOnTab: true
            onActiveFocusChanged: if (activeFocus) overlay.picked = index
            Accessible.role: Accessible.Grouping
            Accessible.name: Tr.t("zones.circle", { i: index + 1 })

            Keys.onPressed: event => {
                const d = { [Qt.Key_Left]: [-1, 0], [Qt.Key_Right]: [1, 0], [Qt.Key_Up]: [0, -1], [Qt.Key_Down]: [0, 1] }[event.key]
                const grow = { [Qt.Key_Plus]: 1.08, [Qt.Key_Equal]: 1.08, [Qt.Key_Minus]: 1 / 1.08 }[event.key]
                event.accepted = true
                if (grow)
                    Dev.setZone(index, Zones.resized(zone, zone[2] * grow), "zone-keys")
                else if (d)
                    Dev.setZone(index, Zones.moved(Dev.place, zone, centre[0] + d[0] * 0.01, centre[1] + d[1] * 0.01), "zone-keys")
                else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace)
                    Dev.removeZone(index)
                else
                    event.accepted = false
            }

            Shape {
                anchors.fill: parent
                preferredRendererType: Shape.CurveRenderer
                ShapePath {
                    strokeColor: Theme.accent
                    strokeWidth: circle.on ? 3 : 2
                    strokeStyle: circle.on ? ShapePath.SolidLine : ShapePath.DashLine
                    dashPattern: [4, 3]
                    fillColor: "transparent"
                    PathAngleArc {
                        centerX: circle.width / 2
                        centerY: circle.height / 2
                        radiusX: circle.width / 2
                        radiusY: circle.height / 2
                        startAngle: 0
                        sweepAngle: 360
                    }
                }
            }
            FrameDrag {
                anchors.fill: parent
                space: overlay
                cursorShape: Qt.SizeAllCursor
                onStarted: {
                    circle.forceActiveFocus()
                    circle.from = circle.centre
                    overlay.gesture++
                }
                onDragged: (dx, dy) => Dev.setZone(circle.index, Zones.moved(Dev.place, circle.zone, circle.from[0] + dx, circle.from[1] + dy), "#zone" + overlay.gesture)
            }
            Rectangle { // poignée de taille
                x: circle.width * 0.854 - width / 2
                y: circle.height * 0.854 - height / 2
                width: Theme.compact ? 24 : 18
                height: width
                radius: width / 2
                color: Theme.accent
                border { width: 2; color: "#000000" }

                FrameDrag {
                    // Large pour le doigt, mais sans couvrir le centre d'un petit cercle, qui sert à le déplacer
                    readonly property real away: Math.max(0, 22 - 0.2 * circle.width)
                    x: (parent.width - width) / 2 + away
                    y: (parent.height - height) / 2 + away
                    width: 44
                    height: 44
                    space: overlay
                    cursorShape: Qt.SizeFDiagCursor
                    onStarted: {
                        circle.forceActiveFocus()
                        circle.from = circle.centre
                        overlay.gesture++
                    }
                    onDragged: (dx, dy) => {
                        const px = (start.x + dx - circle.from[0]) * overlay.width, py = (start.y + dy - circle.from[1]) * overlay.height
                        Dev.setZone(circle.index, Zones.resized(circle.zone, Math.hypot(px, py) / overlay.width / Dev.place[6]), "#zone" + overlay.gesture)
                    }
                }
            }
        }
    }
}
