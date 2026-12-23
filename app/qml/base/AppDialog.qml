import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Fenêtre par-dessus l'écran ; sur téléphone, elle monte du bas ou prend toute la place (`wide`).
Popup {
    id: dialog
    property string title
    property bool wide: false
    property bool full: false
    property real pad: 0 // marges du haut et du bas du contenu
    property real wanted: wide ? 860 : 520
    default property alias content: body.data

    readonly property real safeBottom: Overlay.overlay?.SafeArea.margins.bottom ?? 0
    readonly property real safeTop: Overlay.overlay?.SafeArea.margins.top ?? 0
    readonly property bool filling: full && Theme.compact || wide && Theme.compact

    parent: Overlay.overlay
    modal: true
    focus: true
    padding: 0
    width: filling || Theme.compact && !Theme.landscape ? Theme.width : full ? Theme.width * 0.96 : Math.min(wanted, Theme.width * 0.94)
    height: filling ? Theme.height : full ? Theme.height * 0.94 : Math.min(implicitHeight, Theme.height * 0.92)
    x: (Theme.width - width) / 2
    y: Theme.compact && !filling ? Theme.height - height : (Theme.height - height) / 2
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: destroy()

    Overlay.modal: Rectangle { color: "#a6000000" }

    background: Rectangle {
        color: Theme.panel
        border.color: Theme.line
        border.width: dialog.filling ? 0 : 1
        radius: dialog.filling ? 0 : 12
    }
    contentItem: ColumnLayout {
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.compact ? 16 : 22
            Layout.rightMargin: 12
            Layout.topMargin: 8 + (dialog.filling ? dialog.safeTop : 0)
            Layout.bottomMargin: 8
            spacing: 12

            Txt {
                text: dialog.title
                kind: Txt.H2
                wrapMode: Text.NoWrap
                elide: Text.ElideMiddle
                Layout.fillWidth: true
            }
            IconBtn {
                glyph: "close"
                text: Tr.t("common.close")
                onClicked: dialog.close()
            }
        }
        Item {
            id: body
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.bottomMargin: dialog.safeBottom
            // Le plus haut des contenus : l'un peut remplacer l'autre
            implicitHeight: {
                let most = 0
                for (const child of children)
                    most = Math.max(most, child.implicitHeight)
                return most ? most + dialog.pad : 0
            }
        }
    }
}
