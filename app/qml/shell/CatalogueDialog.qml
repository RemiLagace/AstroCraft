import QtQuick
import QtQuick.Layouts

// Avant de télécharger le catalogue d'étoiles : ce que c'est, sa taille, et le choix de renoncer.
AppDialog {
    id: dialog
    readonly property var catalogue: Store.catalogue ?? ({ bytes: 0, received: 0 })
    readonly property string size: Tr.bytes(catalogue.bytes)
    pad: 24
    title: Tr.t("catalogue.ask")

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        anchors.topMargin: 4
        spacing: 14

        Txt { text: Tr.t("catalogue.ask.text", { size: dialog.size }); Layout.fillWidth: true }
        Txt {
            visible: dialog.catalogue.received >= 1e6
            text: Tr.t("catalogue.ask.resume", { done: Tr.bytes(dialog.catalogue.received) })
            Layout.fillWidth: true
        }
        Txt { text: Tr.t("catalogue.ask.wifi"); kind: Txt.Muted; Layout.fillWidth: true }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 10
            Btn { text: Tr.t("common.cancel"); onClicked: dialog.close() }
            Btn {
                kind: "primary"
                glyph: "download"
                text: Tr.t("catalogue.accept")
                onClicked: {
                    Store.fetchCatalogue()
                    dialog.close()
                }
            }
        }
    }
}
