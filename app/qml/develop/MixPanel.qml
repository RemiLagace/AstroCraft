pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

ColumnLayout {
    spacing: 10

    Txt { text: Tr.t("mix.title"); kind: Txt.H3; Layout.fillWidth: true }
    Txt { text: Tr.t("mix.help"); kind: Txt.Muted; Layout.fillWidth: true }
    Txt {
        visible: Boolean(Recipe.value.base)
        text: visible ? Tr.t("mix.base", { name: Tr.label("palette", Recipe.value.base) }) : ""
        kind: Txt.Small
        Layout.fillWidth: true
    }
    Repeater {
        model: Mixing.stacks

        ColumnLayout {
            id: stack
            required property string modelData
            spacing: 0
            Layout.fillWidth: true
            Layout.topMargin: 6

            Txt {
                text: Tr.has("stack." + stack.modelData) ? Tr.t("stack." + stack.modelData) : Tr.filterLong(stack.modelData)
                kind: Txt.Strong
                Layout.fillWidth: true
            }
            Repeater {
                model: ["red", "green", "blue"]
                SmallSlider {
                    required property string modelData
                    required property int index
                    text: Tr.t("mix." + modelData)
                    from: -Mixing.reach
                    to: Mixing.reach
                    stepSize: 0.05
                    value: Mixing.part(stack.modelData, index)
                    shown: Tr.minus(Tr.num(Math.round(Mixing.part(stack.modelData, index) * 100)))
                    Layout.fillWidth: true
                    onMoved: v => Mixing.setPart(stack.modelData, index, v)
                }
            }
        }
    }
}
