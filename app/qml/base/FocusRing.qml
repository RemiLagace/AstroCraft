import QtQuick

// Contour de la commande choisie au clavier.
Rectangle {
    property bool shown: false
    property real gap: 3

    visible: shown
    anchors.fill: parent
    anchors.margins: -gap
    color: "transparent"
    border.color: Theme.accent
    border.width: 2
    radius: Theme.radius + gap
    z: 5
}
