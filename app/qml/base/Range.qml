import QtQuick
import QtQuick.Controls.Basic

// Curseur. La partie colorée part de zéro quand l'échelle a deux sens.
Slider {
    id: range
    property string label
    readonly property real zero: from < 0 && to > 0 ? -from / (to - from) : 0

    implicitWidth: 120
    implicitHeight: Theme.compact ? 44 : 28
    padding: 0
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Slider
    Accessible.name: label

    background: Rectangle {
        x: range.handle.width / 2
        y: (range.height - height) / 2
        width: range.width - range.handle.width
        height: 4
        radius: 2
        color: Theme.lineStrong

        Rectangle {
            x: parent.width * Math.min(range.zero, range.visualPosition)
            width: parent.width * Math.abs(range.visualPosition - range.zero)
            height: parent.height
            radius: 2
            color: Theme.accent
        }
    }
    handle: Rectangle {
        x: range.visualPosition * (range.width - width)
        y: (range.height - height) / 2
        implicitWidth: Theme.compact ? 24 : 18
        implicitHeight: implicitWidth
        radius: width / 2
        color: range.pressed ? Theme.accentHover : Theme.text

        FocusRing { shown: range.visualFocus; radius: width / 2 }
    }
}
