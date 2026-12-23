pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

// Choix exclusif, en pastilles qui passent à la ligne au besoin. `options` : [{value, label, tip}]
Flow {
    id: choice
    property var options: []
    property var value
    property string label
    signal chosen(var value)

    spacing: 6
    Accessible.role: Accessible.Grouping
    Accessible.name: label

    function step(from, by) {
        const next = repeater.itemAt((from + by + options.length) % options.length) as AbstractButton
        next.forceActiveFocus(Qt.TabFocusReason)
        next.clicked()
    }

    Repeater {
        id: repeater
        model: choice.options

        AbstractButton {
            id: chip
            required property var modelData
            required property int index
            readonly property bool on: modelData.value === choice.value

            text: modelData.label
            implicitHeight: Theme.compact ? 44 : 34
            implicitWidth: Math.max(implicitHeight, words.implicitWidth + 26)
            focusPolicy: Qt.StrongFocus
            Accessible.role: Accessible.RadioButton
            Accessible.name: text
            Accessible.checked: on
            Accessible.description: modelData.tip ?? ""
            Keys.onLeftPressed: choice.step(index, -1)
            Keys.onRightPressed: choice.step(index, 1)
            onClicked: if (!on) choice.chosen(modelData.value)

            contentItem: Text {
                id: words
                text: chip.text
                textFormat: Text.PlainText
                color: Theme.text
                font.pixelSize: 14
                elide: Text.ElideRight
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
            }
            background: Rectangle {
                radius: Theme.radius
                color: chip.on ? Theme.accentSoft : chip.hovered ? Theme.hover : "transparent"
                border.color: chip.on ? Theme.accent : Theme.lineStrong

                FocusRing { shown: chip.visualFocus; gap: 2 }
            }
            HoverHandler { cursorShape: Qt.PointingHandCursor }
            Tip { text: chip.modelData.tip ?? ""; shown: chip.hovered }
        }
    }
}
