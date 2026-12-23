import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

AbstractButton {
    id: card
    property string name
    readonly property bool on: Recipe.value.palette === name

    text: Tr.label("palette", name)
    implicitHeight: title.implicitHeight + help.implicitHeight + 22 + width * 2 / 3
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.RadioButton
    Accessible.name: text
    Accessible.description: help.text
    Accessible.checked: on
    onClicked: if (!on) Mixing.choose(name)

    contentItem: Item {
        Rectangle {
            id: sample
            x: 1
            y: 1
            width: parent.width - 2
            height: card.width * 2 / 3
            color: "#000000"
            topLeftRadius: 7
            topRightRadius: 7
            Photo {
                anchors.fill: parent
                cover: true
                source: Dev.paletteImages[card.name] ?? ""
            }
        }
        ColumnLayout {
            id: words
            anchors { top: sample.bottom; left: parent.left; right: parent.right; margins: 9 }
            spacing: 2
            Txt { id: title; text: card.text; font.pixelSize: 14; font.weight: Font.DemiBold; Layout.fillWidth: true }
            Txt { id: help; text: Tr.label("palette", card.name + ".help"); font.pixelSize: 12; color: Theme.muted; Layout.fillWidth: true }
            Item { Layout.fillHeight: true }
        }
    }
    background: Rectangle {
        radius: Theme.radius
        color: card.on ? Theme.accentSoft : card.hovered || card.down ? Theme.hover : Theme.raised
        border { width: card.on ? 2 : 1; color: card.on ? Theme.accent : Theme.line }
        FocusRing { shown: card.visualFocus }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
