pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Choix de la palette : la photo de l'utilisateur dans chacune, puis le mélangeur personnalisé.
ColumnLayout {
    id: panel
    readonly property bool custom: Recipe.value.palette === "CUSTOM"
    spacing: 18
    Component.onCompleted: Dev.loadPalettes()

    Connections {
        target: Store
        function onBuiltChanged() { Dev.loadPalettes() }
    }
    GridLayout {
        columns: Math.max(2, Math.floor(panel.width / 168))
        columnSpacing: 8
        rowSpacing: 8
        uniformCellWidths: true
        Layout.fillWidth: true

        Repeater {
            model: Store.palettes
            PaletteCard {
                required property string modelData
                name: modelData
                Layout.fillWidth: true
                Layout.fillHeight: true
            }
        }
    }
    MixPanel { visible: panel.custom; Layout.fillWidth: true }
    VividPanel { visible: panel.custom; Layout.fillWidth: true }
}
