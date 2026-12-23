import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Bouton radio, avec une phrase d'aide et un détail à droite au besoin. L'appelant change `on` lui-même.
AbstractButton {
    id: radio
    property bool on: false
    property string help
    property string side
    signal chosen()

    implicitWidth: row.implicitWidth + 8
    implicitHeight: Math.max(Theme.compact ? 44 : 30, row.implicitHeight + 8)
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.RadioButton
    Accessible.name: text
    Accessible.description: help
    Accessible.checked: on
    onClicked: if (!on) chosen()

    contentItem: RowLayout {
        id: row
        spacing: 12

        Rectangle {
            implicitWidth: 20
            implicitHeight: 20
            radius: 10
            color: "transparent"
            border.color: radio.on ? Theme.accent : Theme.lineStrong
            border.width: radio.on ? 2 : 1
            Layout.alignment: Qt.AlignTop
            Layout.topMargin: 3

            Rectangle {
                anchors.centerIn: parent
                visible: radio.on
                width: 10
                height: 10
                radius: 5
                color: Theme.accent
            }
        }
        ColumnLayout {
            spacing: 1
            Layout.fillWidth: true

            RowLayout {
                spacing: 10
                Layout.fillWidth: true
                Txt { text: radio.text; font.pixelSize: 14; Layout.fillWidth: true }
                Txt { visible: radio.side !== ""; text: radio.side; kind: Txt.Small; wrapMode: Text.NoWrap }
            }
            Txt { visible: radio.help !== ""; text: radio.help; kind: Txt.Small; Layout.fillWidth: true }
        }
    }
    background: Rectangle {
        radius: 6
        color: radio.hovered ? Theme.hover : "transparent"

        FocusRing { shown: radio.visualFocus; gap: 1 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
