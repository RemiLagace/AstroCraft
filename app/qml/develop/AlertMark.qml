import QtQuick

// « ! » : quelque chose à corriger dans cette étape.
Rectangle {
    implicitWidth: 24
    implicitHeight: 24
    radius: height / 2
    color: Theme.alert
    border { width: 2; color: "#000000" }
    Txt { anchors.centerIn: parent; text: "!"; color: Theme.inkOnAccent; font.pixelSize: parent.height * 0.66; font.weight: Font.Bold; lineHeight: 1 }
}
