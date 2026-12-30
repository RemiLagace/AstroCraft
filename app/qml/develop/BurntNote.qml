import QtQuick

// Avertissement : une partie de l'objet est toute blanche, et le réglage à changer.
// Il garde sa place même quand il se tait : sinon les curseurs bougeraient sous le doigt au moment où il disparaît.
Note {
    readonly property bool shown: Dev.burntStep !== "" && Dev.burntStep === Dev.node
    silent: !shown
    opacity: shown ? 1 : 0
    text: Tr.t("develop.burnt.warning") + " " + (["", "core"].includes(Dev.burntBy) ? Tr.t("develop.burnt.core")
        : Tr.t("develop.burnt.lower", { setting: Tr.t("param." + Dev.burntBy) }))
    color: Theme.alert
}
