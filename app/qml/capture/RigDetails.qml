import QtQuick
import QtQuick.Layouts

// Appareils branchés, repos du télescope, débranchement.
Disclosure {
    id: details
    readonly property var rig: Scope.rig
    title: Tr.t("rig.title")

    Facts {
        lines: ["mount", "camera", "wheel", "focuser"].filter(k => details.rig?.names?.[k])
            .map(k => ({ name: Tr.t("rig." + k), value: details.rig.names[k] }))
        Layout.fillWidth: true
    }
    Txt {
        visible: Boolean(details.rig?.mount)
        text: details.rig?.mount ? Tr.t("rig.coords", { ra: details.rig.mount.ra.toFixed(3), dec: details.rig.mount.dec.toFixed(3) }) : ""
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    Flow {
        spacing: 10
        Layout.fillWidth: true

        Btn {
            visible: Boolean(details.rig?.mount)
            text: Tr.t("rig.park")
            tip: Tr.t("rig.park.help")
            small: true
            onClicked: Scope.command("park").then(ok => { if (ok) Ui.toast(Tr.t("rig.parking")) })
        }
        Btn {
            visible: Boolean(details.rig?.mount)
            text: Tr.t("rig.unpark")
            small: true
            onClicked: Scope.command("unpark")
        }
        Btn {
            text: Tr.t("rig.disconnect")
            small: true
            onClicked: Scope.command("disconnect")
        }
    }
    Txt {
        visible: Scope.simulated
        text: Tr.t("rig.simulated")
        kind: Txt.Muted
        Layout.fillWidth: true
    }
}
