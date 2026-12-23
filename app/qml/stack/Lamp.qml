import QtQuick
import QtQuick.Layouts

// Voyant : déjà prêt, ou à calculer.
RowLayout {
    id: lamp
    property bool on: false
    property string name
    property string detail: Tr.t(on ? "lamp.reused" : "lamp.todo")
    property string help

    spacing: 10
    Layout.fillWidth: true
    Accessible.role: Accessible.StaticText
    Accessible.name: name + ", " + detail
    Accessible.description: help

    Rectangle {
        implicitWidth: 14
        implicitHeight: 14
        radius: 7
        color: lamp.on ? Theme.accent : "transparent"
        border { width: 2; color: lamp.on ? Theme.accent : Theme.lineStrong }
    }
    ColumnLayout {
        spacing: 1
        Layout.fillWidth: true
        Txt { text: lamp.name; Accessible.ignored: true; Layout.fillWidth: true }
        Txt { text: lamp.detail; kind: Txt.Small; Accessible.ignored: true; Layout.fillWidth: true }
    }
    HoverHandler { id: hover }
    Tip { text: lamp.help; shown: hover.hovered }
}
