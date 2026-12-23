import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

AbstractButton {
    id: row
    property string glyph: "folder"
    property bool on: false

    implicitHeight: Theme.compact ? 44 : 38
    implicitWidth: line.implicitWidth + 28
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: text

    contentItem: Item {
        RowLayout {
            id: line
            anchors { fill: parent; leftMargin: 12; rightMargin: 12 }
            spacing: 10
            Icon { name: row.glyph; size: 18; color: Theme.muted }
            Txt {
                text: row.text
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
        }
    }
    background: Rectangle {
        radius: 6
        color: row.on ? Theme.accentSoft : row.hovered || row.down ? Theme.hover : "transparent"
        FocusRing { shown: row.visualFocus; gap: -2 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
