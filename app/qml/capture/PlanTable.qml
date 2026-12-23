pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Nombre de photos et durée, filtre par filtre.
ColumnLayout {
    id: table
    spacing: 6

    RowLayout {
        spacing: 10
        Layout.fillWidth: true
        Txt { text: Tr.t("plan.filter"); kind: Txt.Small; Layout.fillWidth: true; Layout.preferredWidth: 2 }
        Txt { text: Tr.t("plan.count"); kind: Txt.Small; Layout.fillWidth: true; Layout.preferredWidth: 3 }
        Txt { text: Tr.t("plan.exposure"); kind: Txt.Small; Layout.fillWidth: true; Layout.preferredWidth: 3 }
    }
    Repeater {
        model: Scope.plan.length

        RowLayout {
            id: row
            required property int index
            readonly property var entry: Scope.plan[index] ?? ({ filter: "", count: 1, exposure: 1 })

            function set(key, value, most) { Scope.setRow(index, key, Math.min(Math.max(1, Math.round(value)), most)) }

            spacing: 10
            Layout.fillWidth: true

            Txt {
                text: row.entry.filter || Tr.t("plan.nofilter")
                Layout.fillWidth: true
                Layout.preferredWidth: 2
            }
            NumberInput {
                label: Tr.t("plan.count") + " " + (row.entry.filter ?? "")
                value: row.entry.count
                Layout.fillWidth: true
                Layout.preferredWidth: 3
                onEntered: v => row.set("count", v, 5000)
            }
            NumberInput {
                label: Tr.t("plan.exposure") + " " + (row.entry.filter ?? "")
                value: row.entry.exposure
                Layout.fillWidth: true
                Layout.preferredWidth: 3
                onEntered: v => row.set("exposure", v, 1800)
            }
        }
    }
}
