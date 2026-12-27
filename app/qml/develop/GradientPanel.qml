pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Fond du ciel : force de la correction, et cercles à protéger si elle est « sur mesure ».
ColumnLayout {
    id: panel
    property var limits: [0, 5, 5]
    spacing: 8

    Txt { text: Tr.t("param.gradient"); kind: Txt.Strong; Layout.fillWidth: true }
    Choice {
        label: Tr.t("param.gradient")
        options: [0, Dev.autoSky, 1, 2, 3, Dev.customSky].filter(v => v >= panel.limits[0] && v <= panel.limits[1]).map(v => ({ value: v, label: Tr.t("gradient." + v) }))
        value: Recipe.value.gradient
        Layout.fillWidth: true
        onChosen: value => Dev.setGradient(value)
    }
    Txt { text: Tr.t("param.gradient.help"); kind: Txt.Small; Layout.fillWidth: true }

    ColumnLayout {
        visible: Dev.doubtful
        spacing: 0
        Layout.fillWidth: true

        Note { text: Tr.t("develop.auto.doubt"); Layout.fillWidth: true }
        Flow {
            spacing: 18
            Layout.fillWidth: true
            Layout.leftMargin: 28

            LinkBtn {
                text: Tr.t("develop.auto.circle")
                onClicked: Dev.setGradient(Dev.customSky)
            }
            LinkBtn {
                text: Tr.t("develop.auto.gentle")
                onClicked: Dev.setGradient(1)
            }
        }
    }
    ViewSwitch {
        visible: Dev.hasGlow
        text: Tr.t("develop.glow")
        help: Tr.t("develop.glow.help")
        on: Dev.glow
        Layout.fillWidth: true
        Layout.topMargin: 10
        onFlipped: Dev.lookGlow(!Dev.glow)
    }
    CirclesPanel {
        visible: Dev.circling
        title: Tr.t("param.zones")
        help: Tr.t("param.zones.help")
        Layout.fillWidth: true
        Layout.topMargin: 10
    }
}
