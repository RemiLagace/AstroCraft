pragma ComponentBehavior: Bound
import QtQuick
import "../logic/crop.js" as Frame

// Cadre de recadrage à poignées, posé sur l'aperçu entier.
Item {
    id: overlay
    readonly property var q: Frame.rect(Recipe.value)
    property int gesture: 0

    function nudge(handle, event) {
        const d = { [Qt.Key_Left]: [-1, 0], [Qt.Key_Right]: [1, 0], [Qt.Key_Up]: [0, -1], [Qt.Key_Down]: [0, 1] }[event.key]
        if (!d)
            return
        const by = event.modifiers & Qt.ShiftModifier ? 0.05 : 0.01
        Crop.drag(q, handle, d[0] * by, d[1] * by, "crop-keys")
        event.accepted = true
    }

    Shade { hole: Qt.rect(overlay.q.l * overlay.width, overlay.q.t * overlay.height, frame.width, frame.height) }

    Rectangle {
        id: frame
        x: overlay.q.l * overlay.width
        y: overlay.q.t * overlay.height
        width: (overlay.q.r - overlay.q.l) * overlay.width
        height: (overlay.q.b - overlay.q.t) * overlay.height
        color: "transparent"
        border.color: Theme.text
        activeFocusOnTab: true
        Accessible.role: Accessible.Grouping
        Accessible.name: Tr.t("crop.frame")
        Keys.onPressed: event => overlay.nudge(null, event)

        Repeater { // tiers
            model: 4
            Rectangle {
                required property int index
                x: index < 2 ? frame.width * (index + 1) / 3 : 0
                y: index < 2 ? 0 : frame.height * (index - 1) / 3
                width: index < 2 ? 1 : frame.width
                height: index < 2 ? frame.height : 1
                color: Theme.text
                opacity: 0.38
            }
        }
        FocusRing { shown: frame.activeFocus; radius: 0 }
        FrameDrag {
            anchors.fill: parent
            space: overlay
            cursorShape: Qt.SizeAllCursor
            property var from
            onStarted: {
                frame.forceActiveFocus()
                from = overlay.q
                overlay.gesture++
            }
            onDragged: (dx, dy) => Crop.drag(from, null, dx, dy, "#crop" + overlay.gesture)
        }
    }
    Repeater {
        model: Frame.HANDLES

        Item {
            id: grip
            required property var modelData
            property var from
            width: Theme.compact ? 44 : 30
            height: width
            x: frame.x + frame.width * (modelData.x + 1) / 2 - width / 2
            y: frame.y + frame.height * (modelData.y + 1) / 2 - height / 2
            activeFocusOnTab: true
            Accessible.role: Accessible.Button
            Accessible.name: Tr.t("crop.handle." + modelData.name)
            Keys.onPressed: event => overlay.nudge(modelData, event)

            Rectangle {
                anchors.centerIn: parent
                width: Theme.compact ? 16 : 12
                height: width
                radius: 3
                color: Theme.accent
                border.color: "#000000"
                FocusRing { shown: grip.activeFocus }
            }
            FrameDrag {
                anchors.fill: parent
                space: overlay
                cursorShape: grip.modelData.y === 0 ? Qt.SizeHorCursor : grip.modelData.x === 0 ? Qt.SizeVerCursor
                    : grip.modelData.x === grip.modelData.y ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
                onStarted: {
                    grip.forceActiveFocus()
                    grip.from = overlay.q
                    overlay.gesture++
                }
                onDragged: (dx, dy) => Crop.drag(grip.from, grip.modelData, dx, dy, "#crop" + overlay.gesture)
            }
        }
    }
}
