pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Raccourcis du choix de dossier : à gauche, ou en ligne qui défile sur un téléphone.
Rectangle {
    bottomLeftRadius: Theme.compact ? 0 : 12 // suit le coin de la fenêtre
    id: shortcuts
    property var places: []
    property string current
    property string help
    readonly property bool flat: Theme.width < 640
    signal picked(string path)

    implicitWidth: 214
    implicitHeight: flat ? column.implicitHeight + 12 : 200
    color: Theme.bg

    ColumnLayout {
        id: column
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 6 }
        spacing: 4

        Flickable {
            clip: true
            contentWidth: grid.implicitWidth
            contentHeight: grid.implicitHeight
            implicitHeight: grid.implicitHeight
            interactive: shortcuts.flat
            Layout.fillWidth: true

            GridLayout {
                id: grid
                width: shortcuts.flat ? implicitWidth : parent?.width ?? 0
                columns: shortcuts.flat ? 99 : 1
                rowSpacing: 2
                columnSpacing: 2

                Repeater {
                    model: shortcuts.places

                    FolderRow {
                        required property var modelData
                        text: modelData.name ?? Tr.label("browse", modelData.code)
                        glyph: modelData.name ? "drive" : "folder"
                        on: modelData.path === shortcuts.current
                        Layout.fillWidth: true
                        onClicked: shortcuts.picked(modelData.path)
                    }
                }
            }
        }
        Txt {
            visible: text !== ""
            text: shortcuts.help
            kind: Txt.Small
            Layout.fillWidth: true
            Layout.margins: 10
        }
    }
}
