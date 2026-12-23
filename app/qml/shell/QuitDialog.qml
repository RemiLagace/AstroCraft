import QtQuick
import QtQuick.Layouts

// Fermer pendant un calcul ou une séance : on dit ce qui sera perdu.
AppDialog {
    id: dialog
    property string lost
    signal accepted()
    pad: 24
    title: Tr.t("quit.ask")

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        anchors.topMargin: 4
        spacing: 16

        Txt { text: Tr.label("quit", dialog.lost); Layout.fillWidth: true }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 10
            Btn { text: Tr.t("common.cancel"); onClicked: dialog.close() }
            Btn {
                kind: "primary"
                text: Tr.t("quit")
                onClicked: {
                    dialog.accepted()
                    dialog.close()
                }
            }
        }
    }
}
