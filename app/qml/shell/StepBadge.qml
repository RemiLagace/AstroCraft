import QtQuick

// Numéro d'une étape, ou un crochet une fois terminée.
Rectangle {
    id: badge
    property int number
    property bool done: false
    property bool filled: false
    property color ink: Theme.text

    implicitWidth: 22
    implicitHeight: 22
    radius: 11
    color: filled ? Theme.accent : "transparent"
    border.color: done || filled ? Theme.accent : ink

    Icon {
        visible: badge.done
        anchors.centerIn: parent
        name: "check"
        size: 13
        color: Theme.accent
    }
    Txt {
        visible: !badge.done
        anchors.centerIn: parent
        text: Tr.num(badge.number)
        color: badge.filled ? Theme.inkOnAccent : badge.ink
        font.pixelSize: 12
        font.weight: Font.DemiBold
    }
}
