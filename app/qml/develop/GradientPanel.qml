pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../logic/zones.js" as Zones

// Fond du ciel : force de la correction, et cercles à protéger si elle est « sur mesure ».
ColumnLayout {
    id: panel
    property var limits: [0, 5, 5]
    readonly property int zones: Recipe.value.zones.length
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
    ColumnLayout {
        visible: Dev.hasGlow
        spacing: 4
        Layout.fillWidth: true
        Layout.topMargin: 10

        RowLayout {
            Layout.fillWidth: true
            Txt { text: Tr.t("develop.glow"); kind: Txt.Strong; Layout.fillWidth: true }
            Toggle {
                text: Tr.t("develop.glow")
                on: Dev.glow
                onFlipped: Dev.lookGlow(!Dev.glow)
            }
        }
        Txt { text: Tr.t("develop.glow.help"); kind: Txt.Small; Layout.fillWidth: true }
    }
    ColumnLayout {
        visible: Dev.circling
        spacing: 4
        Layout.fillWidth: true
        Layout.topMargin: 10

        Txt { text: Tr.t("param.zones"); kind: Txt.H3; Layout.fillWidth: true }
        Txt { text: Tr.t("param.zones.help"); kind: Txt.Small; Layout.fillWidth: true }
        Repeater {
            model: panel.zones
            RowLayout {
                id: row
                required property int index
                Layout.fillWidth: true
                Txt { text: Tr.t("zones.circle", { i: row.index + 1 }); Layout.fillWidth: true }
                LinkBtn {
                    text: Tr.t("zones.remove")
                    Accessible.name: Tr.t("zones.remove.label", { i: row.index + 1 })
                    onClicked: Dev.removeZone(row.index)
                }
            }
        }
        Btn {
            visible: panel.zones < Zones.MAX
            small: true
            glyph: "plus"
            text: Tr.t("zones.add")
            onClicked: Dev.addZone()
        }
    }
}
