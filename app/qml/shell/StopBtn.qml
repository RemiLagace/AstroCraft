import QtQuick

// Arrêt d'urgence du télescope, présent sur tous les écrans.
Btn {
    property bool short: false

    visible: Scope.connected
    kind: "warn"
    glyph: "stop"
    small: true
    text: short ? "" : Tr.t("rig.stop")
    tip: Tr.t("rig.stop.help")
    Accessible.name: Tr.t("rig.stop")
    onClicked: Scope.stop()
}
