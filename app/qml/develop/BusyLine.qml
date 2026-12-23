import QtQuick

// Trait animé en haut de l'image, seulement si le calcul se fait attendre.
Item {
    id: line
    property bool busy: false
    height: 3
    clip: true
    visible: wait.done && busy
    onBusyChanged: {
        wait.done = false
        if (busy)
            wait.restart()
    }

    Timer {
        id: wait
        property bool done: false
        interval: 250
        onTriggered: done = true
    }
    Rectangle {
        width: parent.width * 0.4
        height: parent.height
        color: Theme.accent
        SequentialAnimation on x {
            running: line.visible
            loops: Animation.Infinite
            NumberAnimation { from: 0; to: line.width * 0.6; duration: 1100; easing.type: Easing.InOutSine }
            NumberAnimation { from: line.width * 0.6; to: 0; duration: 1100; easing.type: Easing.InOutSine }
        }
    }
}
