import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Partie repliée. `opened` change au clic ; le contenu lourd attend `everOpened`.
ColumnLayout {
    id: fold
    property string title
    property bool opened: false
    property bool everOpened: opened
    default property alias content: body.data

    spacing: 4
    onOpenedChanged: if (opened) everOpened = true

    AbstractButton {
        id: head
        Layout.fillWidth: true
        implicitHeight: Math.max(Theme.compact ? 44 : 32, words.implicitHeight + 8)
        text: fold.title
        focusPolicy: Qt.StrongFocus
        Accessible.role: Accessible.Button
        Accessible.name: text
        Accessible.checked: fold.opened
        onClicked: fold.opened = !fold.opened

        contentItem: RowLayout {
            spacing: 8
            Icon {
                name: fold.opened ? "down" : "right"
                size: 14
                color: Theme.muted
            }
            Txt {
                id: words
                text: head.text
                kind: Txt.Muted
                color: head.hovered ? Theme.text : Theme.muted
                Layout.fillWidth: true
            }
        }
        background: Item { FocusRing { shown: head.visualFocus; gap: 1 } }
        HoverHandler { cursorShape: Qt.PointingHandCursor }
    }
    ColumnLayout {
        id: body
        visible: fold.opened
        spacing: 14
        Layout.fillWidth: true
        Layout.topMargin: 6
        Layout.bottomMargin: 6
    }
}
