import QtQuick
import QtQuick.Layouts

// Un filtre : combien de photos gardées, combien de lumière. Le lien passe dessous si la ligne est trop courte.
GridLayout {
    id: group
    property string filter
    readonly property var info: Store.project?.filters.find(f => f.filter === filter)
    readonly property bool roomy: name.implicitWidth + count.implicitWidth + reset.implicitWidth + 2 * columnSpacing <= width

    columns: roomy ? 3 : 2
    columnSpacing: 14
    rowSpacing: 0
    height: Math.max(48, implicitHeight)

    Txt { id: name; text: Tr.filterLong(group.filter); kind: Txt.H2 }
    Txt {
        id: count
        text: group.info ? Tr.t("sort.group", { kept: group.info.kept, total: group.info.count, time: Tr.duration(group.info.exposure) }) : ""
        kind: Txt.Muted
        wrapMode: Text.NoWrap
        elide: Text.ElideRight
        Layout.fillWidth: !reset.visible || !group.roomy
    }
    LinkBtn {
        id: reset
        visible: Sorting.lights.some(f => f.filter === group.filter && f.manual)
        text: Tr.t("sort.reset")
        onClicked: Sorting.forget(group.filter)
        Layout.columnSpan: group.roomy ? 1 : 2
        Layout.fillWidth: true
    }
}
