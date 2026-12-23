import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Une étape : numéro et nom en haut de la fenêtre, icône et nom sur un téléphone.
AbstractButton {
    id: tab
    property string step
    property int number
    property string glyph
    property bool flat: true
    property bool sideways: false
    readonly property bool current: Store.step === step
    readonly property bool done: Store.stepDone(step)
    readonly property color ink: current ? Theme.text : Theme.muted

    text: Tr.t("nav." + step)
    implicitWidth: flat ? row.implicitWidth + 26 : 60
    implicitHeight: 44
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.PageTab
    Accessible.name: text
    Accessible.selected: current
    Accessible.checked: done
    onClicked: if (!current) Store.go(step)

    contentItem: Item {
        RowLayout {
            id: row
            visible: tab.flat
            anchors.centerIn: parent
            spacing: 8

            StepBadge { number: tab.number; done: tab.done; ink: tab.ink }
            Txt {
                text: tab.text
                color: tab.ink
                wrapMode: Text.NoWrap
                font.weight: tab.current ? Font.DemiBold : Font.Normal
            }
        }
        ColumnLayout {
            visible: !tab.flat
            anchors.centerIn: parent
            width: parent.width
            spacing: tab.sideways ? 0 : 3

            Icon {
                name: tab.glyph
                size: tab.sideways ? 21 : 23
                color: tab.current ? Theme.accent : tab.ink
                Layout.alignment: Qt.AlignHCenter

                Rectangle { // étape terminée
                    visible: tab.done
                    x: parent.width
                    y: -2
                    width: 7
                    height: 7
                    radius: 4
                    color: Theme.accent
                }
            }
            Txt {
                text: tab.text
                color: tab.ink
                font.pixelSize: tab.sideways ? 11 : 12
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                horizontalAlignment: Text.AlignHCenter
                Layout.fillWidth: true
            }
        }
    }
    background: Rectangle {
        color: tab.hovered && !tab.current ? Theme.hover : "transparent"

        Rectangle {
            visible: tab.current
            color: Theme.accent
            x: 0
            y: tab.sideways || !tab.flat ? 0 : parent.height - height
            width: tab.sideways ? 2 : parent.width
            height: tab.sideways ? parent.height : 2
        }
        FocusRing { shown: tab.visualFocus; gap: -4 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
