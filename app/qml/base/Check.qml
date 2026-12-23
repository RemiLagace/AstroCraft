import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Case à cocher, avec une phrase d'aide et un détail à droite au besoin.
AbstractButton {
    id: check
    property bool on: false
    property string help
    property string side
    property bool strong: false
    signal flipped(bool on)

    implicitWidth: row.implicitWidth + 8
    implicitHeight: Math.max(Theme.compact ? 44 : 30, row.implicitHeight + 8)
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.description: help
    Accessible.checked: on
    onClicked: flipped(!on)

    contentItem: RowLayout {
        id: row
        spacing: 12

        Rectangle {
            implicitWidth: 20
            implicitHeight: 20
            radius: 4
            color: check.on ? Theme.accent : "transparent"
            border.color: check.on ? Theme.accent : Theme.lineStrong

            Icon {
                anchors.centerIn: parent
                visible: check.on
                name: "check"
                size: 15
                color: Theme.inkOnAccent
            }
        }
        ColumnLayout {
            spacing: 1
            Layout.fillWidth: true

            Txt {
                text: check.text
                kind: check.strong ? Txt.Strong : Txt.Body
                font.pixelSize: check.strong ? 15 : 14
                Layout.fillWidth: true
            }
            Txt {
                visible: check.help !== ""
                text: check.help
                kind: Txt.Small
                Layout.fillWidth: true
            }
        }
        Txt {
            visible: check.side !== ""
            text: check.side
            kind: Txt.Small
            wrapMode: Text.NoWrap
        }
    }
    background: Rectangle {
        radius: 6
        color: check.hovered ? Theme.hover : "transparent"

        FocusRing { shown: check.visualFocus; gap: 1 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
