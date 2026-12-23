import QtQuick
import QtQuick.Layouts
import "../logic/crop.js" as Frame

// Recadrage : angle, quarts de tour, miroir, format.
ColumnLayout {
    id: panel
    readonly property var r: Recipe.value
    readonly property real tilt: Math.round((r.angle - Frame.quarterOf(r.angle) * 90) * 10) / 10
    spacing: 14

    ColumnLayout {
        spacing: 2
        Layout.fillWidth: true

        RowLayout {
            spacing: 4
            Layout.fillWidth: true
            Txt { text: Tr.t("param.angle"); kind: Txt.Strong; Layout.fillWidth: true }
            NumberInput {
                label: Tr.t("crop.exact")
                decimals: true
                signedValue: true
                value: panel.r.angle
                horizontalAlignment: Text.AlignRight
                Layout.preferredWidth: 84
                Layout.preferredHeight: Theme.compact ? 44 : 32
                onEntered: v => Crop.setAngle(Math.min(Math.max(v, -180), 180))
            }
            Txt { text: "°" }
        }
        Range {
            label: Tr.t("param.angle")
            from: -44.9
            to: 44.9
            stepSize: 0.1
            value: panel.tilt
            Layout.fillWidth: true
            onMoved: Crop.setAngle(Frame.quarterOf(panel.r.angle) * 90 + value, "angle")
            TapHandler {
                gesturePolicy: TapHandler.DragThreshold
                onDoubleTapped: Crop.setAngle(Frame.quarterOf(panel.r.angle) * 90)
            }
        }
        Txt { text: Tr.t("param.angle.help"); kind: Txt.Small; Layout.fillWidth: true }
    }
    GridLayout {
        columns: 2
        columnSpacing: 8
        rowSpacing: 8
        uniformCellWidths: true
        Layout.fillWidth: true

        Btn {
            small: true
            glyph: "undo"
            text: Tr.t("crop.turnleft")
            Accessible.name: Tr.t("crop.turnleft.label")
            Layout.fillWidth: true
            onClicked: Crop.setAngle(panel.r.angle - 90)
        }
        Btn {
            small: true
            glyph: "redo"
            text: Tr.t("crop.turnright")
            Accessible.name: Tr.t("crop.turnright.label")
            Layout.fillWidth: true
            onClicked: Crop.setAngle(panel.r.angle + 90)
        }
        Btn {
            small: true
            text: Tr.t("param.mirror")
            tip: Tr.t("param.mirror.help")
            on: Boolean(panel.r.mirror)
            Accessible.checked: on
            Layout.columnSpan: 2
            Layout.fillWidth: true
            onClicked: Recipe.edit(Frame.flip(panel.r))
        }
    }
    RowLayout {
        Layout.fillWidth: true
        Txt { text: Tr.t("crop.size"); kind: Txt.Strong; Layout.fillWidth: true }
        Txt {
            text: !Dev.size ? "–" : Tr.t("crop.pixels", {
                width: Tr.num(Frame.side(Dev.size[0], panel.r.crop_left, panel.r.crop_right)),
                height: Tr.num(Frame.side(Dev.size[1], panel.r.crop_top, panel.r.crop_bottom))
            })
            horizontalAlignment: Text.AlignRight
        }
    }
    ColumnLayout {
        spacing: 8
        Layout.fillWidth: true

        Txt { text: Tr.t("crop.aspect"); kind: Txt.Strong; Layout.fillWidth: true }
        Choice {
            label: Tr.t("crop.aspect")
            options: Object.keys(Frame.ASPECTS).map(a => ({ value: a, label: Frame.ASPECTS[a] ? a : Tr.t("crop." + a) }))
            value: Crop.aspect
            Layout.fillWidth: true
            onChosen: value => Crop.chooseAspect(value)
        }
        Choice {
            visible: !["free", "1:1"].includes(Crop.aspect)
            label: Tr.t("crop.orientation")
            options: [{ value: false, label: Tr.t("crop.landscape") }, { value: true, label: Tr.t("crop.portrait") }]
            value: Crop.portrait
            Layout.fillWidth: true
            onChosen: value => {
                Crop.portrait = value
                Crop.fit()
            }
        }
        Txt { visible: !Theme.compact; text: Tr.t("crop.frame.help"); kind: Txt.Small; Layout.fillWidth: true }
    }
    Btn { small: true; glyph: "reset"; text: Tr.t("crop.reset"); onClicked: Crop.reset() }
    ColumnLayout {
        spacing: 0
        Layout.fillWidth: true
        RowLayout {
            Layout.fillWidth: true
            Txt { text: Tr.t("param.autocrop"); kind: Txt.Strong; Layout.fillWidth: true }
            Toggle {
                text: Tr.t("param.autocrop")
                on: Boolean(panel.r.autocrop)
                onFlipped: Recipe.change("autocrop", panel.r.autocrop ? 0 : 1)
            }
        }
        Txt { text: Tr.t("param.autocrop.help"); kind: Txt.Small; Layout.fillWidth: true }
    }
    Btn {
        kind: "accent"
        text: Tr.t("crop.done")
        Layout.fillWidth: Theme.compact
        onClicked: Dev.select("light")
    }
}
