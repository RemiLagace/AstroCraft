pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Mise au point : une photo d'essai, une mesure, un petit déplacement.
ColumnLayout {
    id: stage
    readonly property var rig: Scope.rig

    spacing: 14

    Txt {
        text: Tr.t(stage.rig?.mount?.slewing ? "focus.wait" : !Scope.tested ? "focus.help" : Scope.sizes.length ? "focus.compare" : "focus.look")
        Layout.fillWidth: true
    }
    FocusSizes { visible: Scope.sizes.length > 0; Layout.fillWidth: true }

    ColumnLayout {
        visible: Scope.tested && Boolean(stage.rig?.focuser)
        spacing: 8
        Layout.fillWidth: true

        Txt { text: Tr.t("focus.move"); kind: Txt.H3 }
        Txt { text: Tr.t("focus.move.help"); kind: Txt.Muted; Layout.fillWidth: true }
        RowLayout {
            spacing: 8
            uniformCellSizes: true
            Layout.fillWidth: true

            Repeater {
                model: [-100, -10, 10, 100]
                Btn {
                    required property int modelData
                    text: (modelData > 0 ? "+" : "−") + Tr.num(Math.abs(modelData))
                    tip: Tr.t("focus.step", { n: Tr.num(modelData) })
                    small: true
                    leftPadding: 6
                    enabled: !Scope.waiting && !Scope.busy
                    Accessible.name: tip
                    Layout.fillWidth: true
                    onClicked: Scope.moveFocus(modelData)
                }
            }
        }
        Check {
            text: Tr.t("focus.retake")
            on: Scope.retake
            Layout.fillWidth: true
            onFlipped: value => Scope.retake = value
        }
    }
    Disclosure {
        title: Tr.t("common.advanced")
        Layout.fillWidth: true

        Labelled {
            text: Tr.t("shot.exposure")
            Layout.fillWidth: true
            Select {
                label: parent.text
                options: [1, 2, 5, 10, 30].map(s => ({ value: s, label: Tr.exposure(s) }))
                choice: Scope.shotExposure
                Layout.fillWidth: true
                onChosen: value => Scope.shotExposure = value
            }
        }
        Labelled {
            visible: (stage.rig?.filters ?? []).length > 0
            text: Tr.t("shot.filter")
            Layout.fillWidth: true
            Select {
                label: parent.text
                options: (stage.rig?.filters ?? []).map(f => ({ value: f, label: Tr.filterLong(f) }))
                choice: Scope.shotFilter || stage.rig?.filter || stage.rig?.filters?.[0]
                Layout.fillWidth: true
                onChosen: value => Scope.shotFilter = value
            }
        }
    }
}
