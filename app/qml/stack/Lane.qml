import QtQuick
import QtQuick.Layouts

Rectangle {
    id: lane
    property string filter
    property bool active: false
    readonly property var state_: Store.project?.heavy.filters.find(f => f.filter === filter)
    readonly property var info: Store.filters.find(f => f.filter === filter)
    readonly property var calibration: state_?.calibration ?? ({ state: "none" })
    readonly property var used: ["dark", "flat", "bias"].filter(k => calibration[k]).map(k => Tr.tn("count." + k, calibration[k]))
    readonly property bool narrow: Theme.width < 760

    implicitHeight: grid.implicitHeight + 28
    radius: Theme.radius
    color: Theme.panel
    border.color: active ? Theme.accent : "transparent"

    GridLayout {
        id: grid
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: lane.narrow ? 14 : 20 }
        columns: lane.narrow ? 2 : 5
        columnSpacing: 14
        rowSpacing: 14

        ColumnLayout {
            spacing: 2
            Layout.fillWidth: true
            Layout.preferredWidth: 12
            Layout.columnSpan: lane.narrow ? 2 : 1
            Txt { text: Tr.filterLong(lane.filter); kind: Txt.H3; Layout.fillWidth: true }
            Txt {
                text: Tr.tn("count.photos", lane.state_?.count ?? 0) + " · " + Tr.duration(lane.info?.exposure)
                kind: Txt.Small
                Layout.fillWidth: true
            }
        }
        Lamp {
            on: lane.calibration.state !== "none"
            name: Tr.t("lamp.calibration")
            detail: lane.calibration.state === "auto" ? Tr.list(lane.used) : Tr.t("calibration." + lane.calibration.state)
            help: Tr.t("calibration." + lane.calibration.state + ".help")
            Layout.preferredWidth: 13
        }
        Lamp { on: lane.state_?.stack ?? false; name: Tr.t("lamp.stack"); Layout.preferredWidth: 9 }
        Lamp { on: lane.state_?.optics ?? false; name: Tr.t("lamp.optics"); Layout.preferredWidth: 9 }
        Lamp { on: lane.state_?.starless ?? false; name: Tr.t("lamp.starless"); Layout.preferredWidth: 12 }
    }
}
