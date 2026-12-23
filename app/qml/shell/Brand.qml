import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Le nom du programme, qui ramène à l'accueil.
AbstractButton {
    id: brand
    property bool wordless: false

    text: Tr.t("nav.home")
    implicitWidth: wordless ? 44 : row.implicitWidth + 16
    implicitHeight: 44
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: text
    onClicked: Store.go("home")

    contentItem: Item {
        RowLayout {
            id: row
            anchors.centerIn: parent
            spacing: 9

            Rectangle {
                implicitWidth: 24
                implicitHeight: 24
                radius: 12
                color: "transparent"
                border { width: 2.4; color: Theme.accent }

                Rectangle { x: 13; y: 5; width: 6; height: 6; radius: 3; color: Theme.text }
            }
            Txt {
                visible: !brand.wordless
                text: Application.name
                font.weight: Font.DemiBold
            }
        }
    }
    background: Rectangle {
        radius: Theme.radius
        color: brand.hovered ? Theme.hover : "transparent"
        FocusRing { shown: brand.visualFocus; gap: 0 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip { text: brand.text; shown: brand.hovered }
}
