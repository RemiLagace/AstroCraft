import QtQuick
import QtQuick.Controls.Basic

// Bouton à icône seule : `text` est lu par les lecteurs d'écran et montré en infobulle.
AbstractButton {
    id: btn
    property string glyph
    property real size: Theme.tap
    property real glyphSize: 20
    property bool on: false
    property color ink: on ? Theme.accent : Theme.text
    property color fill: "transparent"

    implicitWidth: size
    implicitHeight: size
    opacity: enabled ? 1 : 0.35
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.checked: on

    contentItem: Item {
        Icon {
            anchors.centerIn: parent
            name: btn.glyph
            size: btn.glyphSize
            color: btn.ink
        }
    }
    background: Rectangle {
        radius: Theme.radius
        color: btn.on ? Theme.accentSoft : btn.hovered && btn.enabled || btn.down ? Theme.hover : btn.fill

        FocusRing { shown: btn.visualFocus; gap: 1 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip { text: btn.text; shown: btn.hovered || btn.pressed && Theme.compact }
}
