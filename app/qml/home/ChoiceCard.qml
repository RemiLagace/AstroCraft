import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Un des grands choix de l'accueil : en hauteur sur un grand écran, en largeur sur un téléphone.
AbstractButton {
    id: card
    property string glyph
    property string topic
    readonly property bool flat: Theme.width < 640 || Theme.rail

    text: Tr.t("home." + topic)
    Layout.fillWidth: true
    Layout.fillHeight: true
    implicitHeight: grid.implicitHeight + (flat ? 28 : 52)
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.description: help.text

    contentItem: Item {
        GridLayout {
            id: grid
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: card.flat ? 14 : 24 }
            columns: card.flat ? 2 : 1
            columnSpacing: 16
            rowSpacing: card.flat ? 2 : 8

            Icon {
                name: card.glyph
                size: card.flat ? 32 : 40
                color: Theme.accent
                Layout.alignment: Qt.AlignTop
                Layout.rowSpan: card.flat ? 2 : 1
                Layout.bottomMargin: card.flat ? 0 : 12
            }
            Txt {
                text: card.text
                font.pixelSize: card.flat ? 17 : 19
                font.weight: Font.DemiBold
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: true
            }
            Txt {
                id: help
                text: Tr.t("home." + card.topic + ".help")
                color: Theme.muted
                font.pixelSize: card.flat ? 14 : 15
                Layout.alignment: Qt.AlignTop
                Layout.fillWidth: true
            }
        }
    }
    background: Rectangle {
        radius: 10
        color: card.hovered || card.down ? Theme.raised : Theme.panel
        border.color: card.hovered ? Theme.accent : Theme.line
        FocusRing { shown: card.visualFocus }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
