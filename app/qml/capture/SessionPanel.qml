pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Séance en cours : temps restant et avancement de chaque filtre.
ColumnLayout {
    id: panel
    readonly property var session: Scope.session
    readonly property var plan: session?.plan ?? []
    property bool stopping: false

    spacing: 16

    Txt { text: Tr.t("session.running"); kind: Txt.H1; Layout.fillWidth: true }
    Txt {
        text: Tr.t("session.left", { time: Tr.duration(panel.session?.remaining) })
        font.pixelSize: 28
        font.weight: Font.DemiBold
        Layout.fillWidth: true
    }
    ProgressLine {
        label: Tr.t("session.running")
        value: panel.plan.reduce((x, p) => x + p.done * p.exposure, 0) / (panel.plan.reduce((x, p) => x + p.count * p.exposure, 0) || 1)
        Layout.fillWidth: true
    }
    Repeater {
        model: panel.plan.length

        GridLayout {
            id: row
            required property int index
            readonly property var entry: panel.plan[index] ?? ({ done: 0, count: 1, filter: "" })
            columns: 2
            rowSpacing: 5
            Layout.fillWidth: true

            Txt { text: row.entry.filter ? Tr.filterLong(row.entry.filter) : Tr.t("plan.nofilter"); font.pixelSize: 14; Layout.fillWidth: true }
            Txt { text: Tr.t("session.count", { done: row.entry.done, count: row.entry.count }); kind: Txt.Muted }
            ProgressLine { value: row.entry.done / row.entry.count; Layout.columnSpan: 2; Layout.fillWidth: true }
        }
    }
    Txt { text: Tr.t("session.help"); kind: Txt.Muted; Layout.fillWidth: true }
    Btn {
        text: Tr.t("session.stop")
        enabled: !panel.stopping
        Layout.maximumWidth: panel.width
        onClicked: {
            panel.stopping = true
            Scope.command("session/stop").then(ok => {
                if (ok)
                    Ui.toast(Tr.t("session.stopping"))
                else
                    panel.stopping = false
            })
        }
    }
}
