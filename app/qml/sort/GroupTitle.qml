import QtQuick
import QtQuick.Layouts

// Un filtre : combien de photos gardées, combien de lumière.
RowLayout {
    id: group
    property string filter
    readonly property var info: Store.project?.filters.find(f => f.filter === filter)

    spacing: 14
    height: Math.max(48, implicitHeight)

    Txt { text: Tr.filterLong(group.filter); kind: Txt.H2 }
    Txt {
        text: group.info ? Tr.t("sort.group", { kept: group.info.kept, total: group.info.count, time: Tr.duration(group.info.exposure) }) : ""
        kind: Txt.Muted
        wrapMode: Text.NoWrap
        elide: Text.ElideRight
        Layout.fillWidth: !reset.visible
    }
    LinkBtn {
        id: reset
        visible: Sorting.lights.some(f => f.filter === group.filter && f.manual)
        text: Tr.t("sort.reset")
        onClicked: Sorting.forget(group.filter)
        Layout.fillWidth: true
    }
}
