import QtQuick
import QtQuick.Layouts

// Dernière photo du télescope.
Rectangle {
    color: "#000000"

    ZoomView {
        anchors.fill: parent
        source: Scope.rig?.shot ? "rig/shot.jpg?n=" + Scope.rig.shot : ""
        alt: Tr.t("shot.alt")
    }
    ColumnLayout {
        visible: !Scope.rig?.shot
        anchors.centerIn: parent
        width: Math.min(parent.width - 40, 340)
        spacing: 12

        Icon { name: "telescope"; size: 44; color: Theme.muted; Layout.alignment: Qt.AlignHCenter }
        Txt {
            text: Tr.t("shot.none")
            color: Theme.muted
            horizontalAlignment: Text.AlignHCenter
            Layout.fillWidth: true
        }
    }
}
