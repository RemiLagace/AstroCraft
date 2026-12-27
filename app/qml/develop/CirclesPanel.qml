pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../logic/zones.js" as Zones

// Cercles posés sur l'image dans cette étape : à quoi ils servent, la liste, en ajouter un.
ColumnLayout {
    id: panel
    property string title
    property string help
    property string add: Tr.t("zones.add")
    spacing: 4

    Txt { text: panel.title; kind: Txt.H3; Layout.fillWidth: true }
    Txt { text: panel.help; kind: Txt.Small; Layout.fillWidth: true }
    Repeater {
        model: Dev.circles.length
        RowLayout {
            id: row
            required property int index
            Layout.fillWidth: true
            Txt { text: Tr.t("zones.circle", { i: row.index + 1 }); Layout.fillWidth: true }
            LinkBtn {
                text: Tr.t("zones.remove")
                Accessible.name: Tr.t("zones.remove.label", { i: row.index + 1 })
                onClicked: Dev.removeZone(row.index)
            }
        }
    }
    Btn {
        visible: Dev.circles.length < Zones.MAX
        small: true
        glyph: "plus"
        text: panel.add
        onClicked: Dev.addZone()
    }
}
