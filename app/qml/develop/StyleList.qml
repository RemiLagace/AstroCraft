pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Les mêmes styles sur un téléphone : l'explication de chacun est écrite, faute d'infobulle.
ColumnLayout {
    spacing: 8

    Repeater {
        model: Object.keys(Store.styles)

        AbstractButton {
            id: entry
            required property string modelData
            readonly property bool on: Recipe.hasStyle(modelData)

            text: Tr.t("style." + modelData)
            implicitHeight: words.implicitHeight + 20
            focusPolicy: Qt.StrongFocus
            Accessible.role: Accessible.RadioButton
            Accessible.name: text
            Accessible.checked: on
            Layout.fillWidth: true
            onClicked: Recipe.useStyle(modelData)

            contentItem: Item {
                ColumnLayout {
                    id: words
                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 12 }
                    spacing: 1
                    Txt { text: entry.text; kind: Txt.Strong; Layout.fillWidth: true }
                    Txt { text: Tr.t("style." + entry.modelData + ".help"); kind: Txt.Small; Layout.fillWidth: true }
                }
            }
            background: Rectangle {
                radius: Theme.radius
                color: entry.on ? Theme.accentSoft : entry.down ? Theme.hover : Theme.raised
                border.color: entry.on ? Theme.accent : Theme.line
                FocusRing { shown: entry.visualFocus }
            }
        }
    }
}
