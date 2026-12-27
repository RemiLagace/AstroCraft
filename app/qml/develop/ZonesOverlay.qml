pragma ComponentBehavior: Bound
import QtQuick
import "../logic/zones.js" as Zones

// Cercles posés sur les objets à protéger ou à garder, sur l'image entière ou dans la loupe.
Item {
    id: overlay
    property var place: Dev.place // correspondance entre ce qui est dessous et l'image d'origine
    property real reach: Infinity // place laissée au plus à chaque cercle pour le saisir
    readonly property int count: Dev.circles.length
    property int picked: 0
    property int gesture: 0
    onCountChanged: picked = Math.max(0, count - 1)

    Repeater {
        model: overlay.count

        Item {
            id: circle
            required property int index
            readonly property var zone: Dev.circles[index] ?? [0.5, 0.5, 0.1]
            readonly property var centre: overlay.place ? Zones.toView(overlay.place, zone[0], zone[1]) : [0.5, 0.5]
            readonly property bool on: overlay.picked === index
            readonly property real corner: Math.max(0.354 * width, 26) // du centre à la poignée, à l'écran
            property var from
            function grab() {
                forceActiveFocus()
                from = centre.concat(zone[2])
                overlay.gesture++
            }

            width: 2 * zone[2] * (overlay.place?.[6] ?? 1) * overlay.width
            height: width
            x: centre[0] * overlay.width - width / 2
            y: centre[1] * overlay.height - height / 2
            visible: overlay.place !== null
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
                    Dev.setZone(index, Zones.moved(overlay.place, zone, centre[0] + d[0] * 0.01, centre[1] + d[1] * 0.01), "zone-keys")
                else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace)
                    Dev.removeZone(index)
                else
                    event.accepted = false
            }

            Rectangle { // pas de `Shape` : sans carte graphique, elle déborderait de la loupe
                anchors.fill: parent
                radius: width / 2
                color: mover.pressed ? Qt.alpha(Theme.accent, 0.25) : "transparent" // le cercle est pris
                border { width: circle.on ? 3 : 1.5; color: Qt.alpha(Theme.accent, circle.on ? 1 : 0.8) }
            }
            Rectangle { // centre, par où le cercle se prend
                visible: circle.on || circle.width > overlay.reach
                anchors.centerIn: parent
                width: 6
                height: 6
                radius: 3
                color: Theme.accent
            }
            FrameDrag {
                id: mover
                anchors.centerIn: parent
                width: Math.min(Math.max(circle.width, 44), overlay.reach) // jamais plus petit qu'un doigt
                height: width
                space: overlay
                cursorShape: Qt.SizeAllCursor
                onStarted: circle.grab()
                onDragged: (dx, dy) => Dev.setZone(circle.index, Zones.moved(overlay.place, circle.zone, circle.from[0] + dx, circle.from[1] + dy), "#zone" + overlay.gesture)
            }
            Rectangle { // relie un petit cercle à sa poignée, posée plus loin
                x: circle.width / 2 + circle.width * 0.354
                y: x - height / 2
                width: Math.max(0, (circle.corner - circle.width * 0.354) * Math.SQRT2)
                height: 2
                rotation: 45
                transformOrigin: Item.Left
                color: Theme.accent
            }
            Rectangle { // poignée de taille
                x: circle.width / 2 + circle.corner - width / 2
                y: x
                width: Theme.compact ? 24 : 18
                height: width
                radius: width / 2
                color: Theme.accent
                border { width: 2; color: "#000000" }

                FrameDrag {
                    // Large pour le doigt, mais sans couvrir le centre d'un petit cercle, qui sert à le déplacer
                    readonly property real away: Math.max(0, 36 - circle.corner)
                    x: (parent.width - width) / 2 + away
                    y: (parent.height - height) / 2 + away
                    width: 44
                    height: 44
                    space: overlay
                    cursorShape: Qt.SizeFDiagCursor
                    onStarted: circle.grab()
                    onDragged: (dx, dy) => {
                        // Autant que le doigt s'éloigne du centre : la poignée d'un petit cercle n'est pas sur son bord
                        const far = (x, y) => Math.hypot((x - circle.from[0]) * overlay.width, (y - circle.from[1]) * overlay.height)
                        const more = far(start.x + dx, start.y + dy) - far(start.x, start.y)
                        Dev.setZone(circle.index, Zones.resized(circle.zone, circle.from[2] + more / overlay.width / overlay.place[6]), "#zone" + overlay.gesture)
                    }
                }
            }
        }
    }
}
