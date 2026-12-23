pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Saturation de chaque couleur de l'image finale.
ColumnLayout {
    spacing: 4

    Txt { text: Tr.t("param.vivid"); kind: Txt.H3; Layout.fillWidth: true }
    Txt { text: Tr.t("param.vivid.help"); kind: Txt.Muted; Layout.fillWidth: true; Layout.bottomMargin: 4 }
    Repeater {
        model: Mixing.hues
        SmallSlider {
            required property string modelData
            text: Tr.t("hue." + modelData)
            from: -100
            to: 100
            stepSize: 1
            value: Recipe.value.vivid?.[modelData] ?? 0
            shown: Tr.signed(Recipe.value.vivid?.[modelData] ?? 0)
            Layout.fillWidth: true
            onMoved: v => Mixing.setVivid(modelData, v, "vivid-" + modelData)
            onCleared: Mixing.setVivid(modelData, 0)
        }
    }
    LinkBtn {
        visible: Object.values(Recipe.value.vivid ?? {}).some(Boolean)
        text: Tr.t("vivid.reset")
        onClicked: Mixing.clearVivid()
    }
}
