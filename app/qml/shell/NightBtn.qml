import QtQuick

IconBtn {
    glyph: "moon"
    on: Theme.night
    text: Tr.t("night.toggle")
    onClicked: Store.saveSettings({ night: !Theme.night })
}
