pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Ce que fait le télescope, en une ligne.
Flow {
    id: status
    readonly property var rig: Scope.rig
    spacing: 18

    function words() {
        if (rig?.mount?.slewing)
            return Tr.t("rig.slewing")
        if (rig?.camera?.exposing)
            return Tr.t("rig.exposing", { time: Tr.exposure(Math.ceil(rig.camera.exposure_left || 0)) })
        if (rig?.focuser?.moving)
            return Tr.t("rig.focusing")
        if (rig?.mount?.parked)
            return Tr.t("rig.parked")
        return Tr.t(rig?.mount?.tracking ? "rig.tracking" : "rig.ready")
    }

    RowLayout {
        spacing: 8
        Rectangle {
            implicitWidth: 10
            implicitHeight: 10
            radius: 5
            color: Scope.busy ? Theme.accent : "transparent"
            border { width: 2; color: Theme.accent }
        }
        Txt { text: status.words(); kind: Txt.Strong; font.weight: Font.DemiBold; font.pixelSize: 14 }
    }
    Repeater {
        model: [
            status.rig?.mount?.altitude != null ? Tr.t("rig.altitude", { alt: Tr.num(status.rig.mount.altitude) }) : "",
            status.rig?.filter ? Tr.t("rig.filter", { filter: status.rig.filter }) : "",
            status.rig?.camera?.temperature != null ? Tr.t("rig.temperature", { n: Tr.num(status.rig.camera.temperature) }) : "",
            Scope.running && status.rig?.session?.last?.hfd ? Tr.t("focus.size", { n: status.rig.session.last.hfd }) : ""
        ].filter(Boolean)

        Txt {
            required property string modelData
            text: modelData
            kind: Txt.Muted
        }
    }
}
