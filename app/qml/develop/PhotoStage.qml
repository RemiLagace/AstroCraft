pragma ComponentBehavior: Bound
import QtQuick

// L'image, avec ce qui se pose dessus : cadre, cercles, repère de loupe, outils.
Rectangle {
    id: stage
    color: "#000000"
    clip: true

    ZoomView {
        id: view
        anchors.fill: parent
        inset: Dev.cropping ? (Theme.compact ? 24 : 18) : 0
        bottomInset: Dev.cropping ? 66 : 0
        tapZoom: false
        image: Dev.comparing && Dev.beforeReady ? Dev.before.image : Dev.preview.image
        alt: Tr.t("develop.image.alt", { name: Store.project?.name ?? "" })
        activeFocusOnTab: true
        Accessible.role: Accessible.Graphic
        Accessible.name: alt
        Accessible.description: Tr.t("develop.image.help")
        onTapped: (x, y) => {
            forceActiveFocus()
            if (Dev.mask && Dev.keeping && !Dev.loupe) // loupe ouverte : l'objet se touche dedans, en grand
                Dev.keepAt(x, y, Theme.compact ? 0.09 : 0.04) // assez grand pour le doigt
            else
                Dev.openLoupe(x, y)
        }
        Keys.onPressed: event => {
            const d = { [Qt.Key_Left]: [-1, 0], [Qt.Key_Right]: [1, 0], [Qt.Key_Up]: [0, -1], [Qt.Key_Down]: [0, 1] }[event.key]
            event.accepted = true
            if (d && Dev.loupe)
                Dev.openLoupe(Dev.loupe.x + d[0] * 0.04, Dev.loupe.y + d[1] * 0.04)
            else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !Dev.loupe)
                Dev.openLoupe(0.5, 0.5)
            else if (event.key === Qt.Key_Plus || event.key === Qt.Key_Equal)
                view.zoomTo(view.zoom * 1.25, view.width / 2, view.height / 2)
            else if (event.key === Qt.Key_Minus)
                view.zoomTo(view.zoom / 1.25, view.width / 2, view.height / 2)
            else
                event.accepted = false
        }

        Rectangle { // ce que montre la loupe : un cadre, à ne pas confondre avec un cercle
            objectName: "pane"
            readonly property var part: Dev.pane ?? [0, 0, 1, 1]
            readonly property var whole: Dev.size ?? [1, 1]
            visible: Dev.pane !== null && !Dev.cropping
            width: Math.max(14, part[2] / whole[0] * parent.width)
            height: Math.max(10, part[3] / whole[1] * parent.height)
            x: (part[0] + part[2] / 2) / whole[0] * parent.width - width / 2
            y: (part[1] + part[3] / 2) / whole[1] * parent.height - height / 2
            radius: 2
            color: "transparent"
            border { width: 2; color: Theme.accent }
        }
        CropOverlay {
            visible: Dev.cropping && !Dev.comparing && view.ready
            anchors.fill: parent
        }
        ZonesOverlay {
            visible: (Dev.circling || Dev.keeping) && !Dev.comparing && view.ready
            anchors.fill: parent
        }
    }
    FocusRing { shown: view.activeFocus && Dev.loupe === null; gap: -2; radius: 0 }
    Binding { target: Crop; property: "image"; value: view.whole }

    BusyLine {
        width: parent.width
        busy: Dev.preview.busy
    }
    ViewNote {
        id: note
        anchors { top: parent.top; topMargin: brief ? 6 : 12; horizontalCenter: parent.horizontalCenter }
        most: parent.width - 24
        brief: loupe.visible && loupe.narrow
    }
    PhotoTools {
        anchors { left: parent.left; bottom: parent.bottom; margins: Theme.compact ? 6 : 12 }
    }
    Loupe {
        id: loupe
        visible: Dev.loupe !== null && !Dev.cropping
        room: Qt.size(stage.width, stage.height)
        above: note.visible ? note.y + note.height : 0
    }
}
