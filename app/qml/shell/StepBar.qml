pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Les cinq étapes : dans la barre du haut (`above`), en bas d'un téléphone, ou à gauche en paysage (`rail`).
Rectangle {
    id: bar
    property bool above: false
    property bool rail: false
    property real safeBottom: 0
    readonly property var glyphs: ({ capture: "telescope", sort: "grid", stack: "layers", develop: "sliders", share: "share" })

    implicitWidth: rail ? 68 : grid.implicitWidth
    implicitHeight: above ? 56 : 58 + safeBottom
    color: above ? "transparent" : Theme.panel
    Accessible.role: Accessible.PageTabList
    Accessible.name: Tr.t("nav.steps")

    Rectangle { // trait du côté de l'image
        visible: !bar.above
        x: bar.rail ? parent.width - 1 : 0
        width: bar.rail ? 1 : parent.width
        height: bar.rail ? parent.height : 1
        color: Theme.line
    }
    GridLayout {
        id: grid
        anchors { fill: parent; bottomMargin: bar.safeBottom }
        columns: bar.rail ? 1 : -1
        columnSpacing: bar.above ? 2 : 0
        rowSpacing: 0

        Brand {
            visible: bar.rail
            wordless: true
            Layout.alignment: Qt.AlignHCenter
        }
        Repeater {
            model: ["capture", "sort", "stack", "develop", "share"]

            StepTab {
                required property string modelData
                required property int index
                step: modelData
                number: index + 1
                glyph: bar.glyphs[modelData]
                flat: bar.above
                sideways: bar.rail
                Layout.fillWidth: !bar.above
                Layout.fillHeight: true
            }
        }
        StopBtn {
            short: true
            visible: bar.rail && Scope.connected
            Layout.alignment: Qt.AlignHCenter
        }
        IconBtn {
            visible: bar.rail
            glyph: "gear"
            text: Tr.first(["settings.title", "settings.language"])
            Layout.alignment: Qt.AlignHCenter
            onClicked: Ui.open(settings)
        }
    }
    Component { id: settings; SettingsDialog { } }
}
