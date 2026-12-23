import QtQuick

// Partie de l'image gardée pour le fond d'écran : on la glisse sur l'image.
Item {
    id: overlay
    readonly property var part: Wallpaper.part
    readonly property var centre: Wallpaper.centre

    Shade { hole: Qt.rect(frame.x, frame.y, frame.width, frame.height) }
    Rectangle {
        id: frame
        x: (overlay.centre[0] - overlay.part[0] / 2) * overlay.width
        y: (overlay.centre[1] - overlay.part[1] / 2) * overlay.height
        width: overlay.part[0] * overlay.width
        height: overlay.part[1] * overlay.height
        color: "transparent"
        border { width: 2; color: Theme.accent }
        activeFocusOnTab: true
        Accessible.role: Accessible.Grouping
        Accessible.name: Tr.t("screen.frame")
        Keys.onPressed: event => {
            const d = { [Qt.Key_Left]: [-1, 0], [Qt.Key_Right]: [1, 0], [Qt.Key_Up]: [0, -1], [Qt.Key_Down]: [0, 1] }[event.key]
            if (!d)
                return
            const by = event.modifiers & Qt.ShiftModifier ? 0.05 : 0.01
            Wallpaper.moveTo(overlay.centre[0] + d[0] * by, overlay.centre[1] + d[1] * by)
            event.accepted = true
        }
        FocusRing { shown: frame.activeFocus; radius: 0 }
        FrameDrag {
            property var from
            anchors.fill: parent
            space: overlay
            cursorShape: Qt.SizeAllCursor
            onStarted: {
                frame.forceActiveFocus()
                from = overlay.centre
            }
            onDragged: (dx, dy) => Wallpaper.moveTo(from[0] + dx, from[1] + dy)
        }
    }
}
