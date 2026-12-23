import QtQuick
import QtQuick.Controls.Basic

TextField {
    id: field
    property string label
    signal committed(string text)

    implicitHeight: Theme.compact ? 44 : 40
    leftPadding: 12
    rightPadding: 12
    color: Theme.text
    placeholderTextColor: Theme.muted
    selectionColor: Theme.accent
    selectedTextColor: Theme.inkOnAccent
    font.pixelSize: 15
    selectByMouse: true
    Accessible.name: label !== "" ? label : placeholderText
    onEditingFinished: committed(text)

    background: Rectangle {
        radius: Theme.radius
        color: Theme.bg
        border.color: field.activeFocus ? Theme.accent : Theme.lineStrong
    }
}
