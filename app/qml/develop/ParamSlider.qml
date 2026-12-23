import QtQuick
import QtQuick.Layouts

// Un réglage de la recette : nom, valeur, retour à la valeur conseillée, phrase d'aide.
ColumnLayout {
    id: param
    property string name
    property var limits: [0, 100, 50] // [min, max, conseillée]
    property bool late: false // n'enregistrer qu'au relâchement
    readonly property real value: Recipe.value[name] ?? limits[2]
    readonly property real shown: late && range.pressed ? range.value : value

    spacing: 2

    RowLayout {
        spacing: 4
        Layout.fillWidth: true
        Layout.minimumHeight: Theme.compact ? 36 : 30
        Txt { text: Tr.t("param." + param.name); kind: Txt.Strong; Layout.fillWidth: true }
        IconBtn {
            visible: param.value !== param.limits[2]
            size: Theme.compact ? 44 : 28
            glyph: "reset"
            glyphSize: 16
            ink: Theme.muted
            text: Tr.t("develop.default")
            Layout.topMargin: Theme.compact ? -4 : 0
            Layout.bottomMargin: Theme.compact ? -4 : 0
            onClicked: Recipe.change(param.name, param.limits[2])
        }
        Txt {
            text: param.name === "optics" ? Tr.optics(param.shown) : param.limits[0] < 0 ? Tr.signed(param.shown) : Tr.num(param.shown)
            horizontalAlignment: Text.AlignRight
            wrapMode: Text.NoWrap
            Layout.minimumWidth: 34
        }
    }
    Range {
        id: range
        label: Tr.t("param." + param.name)
        from: param.limits[0]
        to: param.limits[1]
        stepSize: 1
        value: param.value
        Layout.fillWidth: true
        onMoved: if (!param.late || !pressed) Recipe.change(param.name, value, param.name)
        onPressedChanged: if (param.late && !pressed && value !== param.value) Recipe.change(param.name, value, param.name)
        TapHandler {
            gesturePolicy: TapHandler.DragThreshold
            onDoubleTapped: Recipe.change(param.name, param.limits[2])
        }
    }
    Txt { text: Tr.t("param." + param.name + ".help"); kind: Txt.Small; Layout.fillWidth: true }
}
