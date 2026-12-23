pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Un filtre par ligne, un voyant par étape lourde.
ColumnLayout {
    id: lanes
    readonly property var heavy: Store.project?.heavy
    readonly property string active: Store.jobRunning("build") ? Store.job.step.params?.filter ?? "" : ""
    spacing: 8

    Repeater {
        model: Store.lanes
        Lane {
            required property string modelData
            filter: modelData
            active: lanes.active === modelData
            Layout.fillWidth: true
        }
    }
    Repeater {
        model: (lanes.heavy?.filters ?? []).reduce((all, f) => all.concat(f.calibration.notes), []).filter((n, i, all) => all.indexOf(n) === i)
        Note {
            required property string modelData
            text: Tr.t("calibration.note." + modelData)
            Layout.fillWidth: true
        }
    }
    Note {
        readonly property var skipped: Object.keys(lanes.heavy?.skipped ?? {})
        visible: skipped.length > 0
        text: Tr.t("stack.skipped", { filters: Tr.list(skipped) })
        Layout.fillWidth: true
    }
}
