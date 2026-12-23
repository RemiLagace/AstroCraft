import QtQuick
import QtQuick.Controls.Basic

// Interrupteur. L'appelant change `on` lui-même après `flipped`.
AbstractButton {
    id: toggle
    property bool on: false
    property bool tiny: false // dans une carte de la chaîne
    signal flipped()

    implicitWidth: tiny ? 34 : Math.max(44, Theme.tap)
    implicitHeight: tiny ? 24 : Theme.tap
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.CheckBox
    Accessible.name: text
    Accessible.checked: on
    onClicked: flipped()

    contentItem: Item {
        Rectangle {
            id: track
            anchors.centerIn: parent
            width: toggle.tiny ? 26 : 38
            height: toggle.tiny ? 16 : 22
            radius: height / 2
            color: toggle.on ? Theme.accentSoft : Theme.raised
            border.color: toggle.on ? Theme.accent : Theme.lineStrong

            Rectangle {
                width: parent.height - 6
                height: width
                radius: width / 2
                y: 3
                x: toggle.on ? parent.width - width - 3 : 3
                color: toggle.on ? Theme.accent : Theme.muted
                Behavior on x { NumberAnimation { duration: 120 } }
            }
            FocusRing { shown: toggle.visualFocus; radius: track.radius + 3 }
        }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip { text: toggle.text; shown: toggle.hovered }
}
