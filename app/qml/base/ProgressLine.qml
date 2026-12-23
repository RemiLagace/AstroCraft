import QtQuick

Rectangle {
    id: bar
    property real value: 0
    property string label

    implicitWidth: 100
    implicitHeight: 6
    radius: 3
    color: Theme.raised
    Accessible.role: Accessible.ProgressBar
    Accessible.name: label

    Rectangle {
        width: parent.width * Math.min(Math.max(bar.value, 0), 1)
        height: parent.height
        radius: 3
        color: Theme.accent
        Behavior on width { NumberAnimation { duration: 400 } }
    }
}
