import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: settings
    spacing: 8

    Txt { text: Tr.t("rejection.title"); kind: Txt.H3; Layout.fillWidth: true }
    Txt { text: Tr.t("rejection.help"); kind: Txt.Muted; Layout.fillWidth: true }
    Choice {
        label: Tr.t("rejection.title")
        options: ["soft", "normal", "strong"].map(v => ({ value: v, label: Tr.t("rejection." + v) }))
        value: Store.project?.rejection
        Layout.fillWidth: true
        onChosen: value => Net.attempt(Store.patchProject({ rejection: value }))
    }
    ParamSlider {
        name: "optics"
        limits: [0, 100, 50]
        late: true
        Layout.fillWidth: true
        Layout.topMargin: 12
    }
}
