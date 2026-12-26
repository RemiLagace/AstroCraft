import QtQuick
import QtQuick.Layouts

// Effacer une image là où il n'y a pas de corbeille : on le dit avant.
AppDialog {
    id: dialog
    property var file
    signal accepted()

    pad: 24
    title: Tr.t("share.delete.ask")

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        anchors.topMargin: 4
        spacing: 16

        Txt { text: Tr.t("share.delete.forever", { name: dialog.file.name }); Layout.fillWidth: true }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 10
            Btn { text: Tr.t("common.cancel"); focus: true; onClicked: dialog.close() }
            Btn {
                kind: "warn"
                text: Tr.t("share.delete")
                onClicked: {
                    dialog.accepted()
                    dialog.close()
                }
            }
        }
    }
}
