import QtQuick
import QtQuick.Controls.Basic

ScrollBar {
    id: bar
    policy: size < 1 ? ScrollBar.AsNeeded : ScrollBar.AlwaysOff
    padding: 2
    contentItem: Rectangle {
        implicitWidth: Theme.compact ? 3 : 7
        implicitHeight: Theme.compact ? 3 : 7
        radius: 4
        color: bar.pressed ? Theme.muted : Theme.lineStrong
        opacity: bar.active || !Theme.compact ? 0.8 : 0
        Behavior on opacity { NumberAnimation { duration: 200 } }
    }
}
