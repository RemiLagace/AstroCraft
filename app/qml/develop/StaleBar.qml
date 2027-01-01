import QtQuick
import QtQuick.Layouts

// Les étapes lourdes sont à refaire, ou en train de l'être.
Rectangle {
    id: bar
    readonly property bool running: Store.jobRunning("build")
    readonly property var heavy: Store.project?.heavy ?? ({ ready: true, filters: [] })
    readonly property string why: heavy.error ? Net.errorText(heavy.error)
        : Tr.t(!heavy.filters.length || !heavy.filters.every(f => f.stack) ? "stale.photos"
            : heavy.filters.every(f => f.optics) ? "stale.stars" : "stale.optics")

    // Pendant un suivi, les nouvelles photos s'empilent toutes seules : `FollowBar` le dit déjà
    readonly property bool followed: Store.jobRunning("follow") || Follow.mine && !heavy.error && !heavy.filters.every(f => f.stack)

    visible: running || !heavy.ready && !followed
    implicitHeight: row.implicitHeight + 12
    color: Theme.accentSoft

    RowLayout {
        id: row
        anchors { fill: parent; leftMargin: 16; rightMargin: 12 }
        spacing: 12

        Icon { visible: !bar.running; name: "warn"; size: 18; color: Theme.accent }
        Txt {
            text: bar.running ? Tr.step(Store.job.step) : bar.why
            font.pixelSize: 14
            Layout.fillWidth: !bar.running || Theme.compact
        }
        ProgressLine {
            visible: bar.running
            value: Store.job?.progress ?? 0
            label: Tr.t("job.build")
            color: Theme.bg
            Layout.fillWidth: !Theme.compact
        }
        Btn {
            small: true
            kind: bar.running || bar.heavy.error ? "normal" : "accent"
            text: Tr.t(bar.running ? "common.cancel" : bar.heavy.error ? "stack.gosort" : "stack.update")
            onClicked: bar.running ? Store.cancelJob() : bar.heavy.error ? Store.go("sort") : Store.build()
        }
    }
}
