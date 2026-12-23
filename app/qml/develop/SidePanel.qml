import QtQuick
import QtQuick.Layouts

// Colonne de droite, sur un ordinateur.
Rectangle {
    color: Theme.panel

    Rectangle { width: 1; height: parent.height; color: Theme.line; z: 1 }
    ColumnLayout {
        anchors { fill: parent; leftMargin: 1 }
        spacing: 0

        StyleChips {
            visible: !Dev.cropping
            Layout.fillWidth: true
            Layout.margins: 16
        }
        Rectangle { visible: !Dev.cropping; implicitHeight: 1; color: Theme.line; Layout.fillWidth: true }
        ScrollPage {
            id: scroll
            margin: 18
            Layout.fillWidth: true
            Layout.fillHeight: true
            Connections {
                target: Dev
                function onNodeChanged() { scroll.contentY = 0 }
            }
            StepPanel { titled: true; Layout.fillWidth: true }
        }
        Rectangle { implicitHeight: 1; color: Theme.line; Layout.fillWidth: true }
        Btn {
            kind: "primary"
            text: Tr.t("develop.next")
            glyphAfter: "right"
            Layout.fillWidth: true
            Layout.margins: 14
            onClicked: Store.go("share")
        }
    }
}
