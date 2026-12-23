import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

AbstractButton {
    id: btn
    property bool keep: true
    readonly property color ink: keep ? Theme.accent : Theme.text

    text: Tr.t(keep ? "sort.keep" : "sort.aside")
    implicitWidth: row.implicitWidth + 16
    implicitHeight: Theme.compact ? 44 : 34
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.description: tip.text

    contentItem: Item {
        RowLayout {
            id: row
            anchors.centerIn: parent
            spacing: 5
            Icon { name: btn.keep ? "check" : "plus"; size: 15; color: btn.ink }
            Txt { text: btn.text; font.pixelSize: 13; color: btn.ink; wrapMode: Text.NoWrap }
        }
    }
    background: Item {
        Rectangle {
            anchors { fill: parent; topMargin: Theme.compact ? 6 : 2; bottomMargin: anchors.topMargin }
            radius: 6
            color: btn.hovered || btn.down ? Theme.hover : "transparent"
            border.color: btn.keep ? "transparent" : Theme.lineStrong
            FocusRing { shown: btn.visualFocus; gap: 0 }
        }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip { id: tip; text: Tr.t(btn.keep ? "sort.keep.help" : "sort.aside.help"); shown: btn.hovered }
}
