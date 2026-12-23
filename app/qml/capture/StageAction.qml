import QtQuick
import QtQuick.Layouts

// Boutons du temps ouvert.
GridLayout {
    id: actions
    readonly property string stage: Scope.stage
    property bool starting: false

    columns: 1
    rowSpacing: 8

    Btn {
        visible: actions.stage === "target"
        kind: "primary"
        enabled: Scope.target !== null && !Scope.pointing
        text: Scope.target ? Tr.t("target.point", { name: Scope.targetName(Scope.target) }) : Tr.t("target.pick")
        Layout.fillWidth: true
        onClicked: Scope.point()
    }
    Btn {
        visible: actions.stage === "focus"
        kind: Scope.tested ? "normal" : "primary"
        enabled: !Scope.waiting && !Scope.busy
        text: Tr.t(Scope.waiting ? "shot.waiting" : Scope.tested ? "shot.again" : "shot.take")
        Layout.fillWidth: true
        onClicked: Scope.shoot()
    }
    Btn {
        visible: actions.stage === "focus"
        kind: Scope.tested ? "primary" : "normal"
        enabled: !Scope.waiting
        text: Tr.t("focus.done")
        Layout.fillWidth: true
        onClicked: Scope.stage = "shoot"
    }
    Btn {
        visible: actions.stage === "shoot"
        kind: "primary"
        enabled: !actions.starting
        text: Tr.t("session.start")
        Layout.fillWidth: true
        onClicked: {
            actions.starting = true
            Scope.startSession().then(() => actions.starting = false)
        }
    }
}
