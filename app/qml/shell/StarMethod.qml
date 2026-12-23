import QtQuick
import QtQuick.Layouts

// Comment reconnaître les étoiles : à leur forme, ou d'après un catalogue à télécharger une fois.
ColumnLayout {
    id: stars
    readonly property var catalogue: Store.catalogue ?? ({ ready: false, bytes: 0, received: 0, method: "shape" })
    readonly property string size: Tr.bytes(catalogue.bytes)

    spacing: 6

    Txt { text: Tr.t("starmethod.title"); kind: Txt.H3; Layout.fillWidth: true }
    Radio {
        text: Tr.t("starmethod.shape")
        help: Tr.t("starmethod.shape.help")
        on: stars.catalogue.method !== "catalogue"
        Layout.fillWidth: true
        onChosen: Store.chooseStars("shape")
    }
    Radio {
        text: Tr.t("starmethod.catalogue")
        help: Tr.t("starmethod.catalogue.help")
        side: stars.catalogue.ready || !stars.catalogue.bytes ? "" : Tr.t("catalogue.tofetch", { size: stars.size })
        on: stars.catalogue.method === "catalogue"
        enabled: !Store.receiving
        Layout.fillWidth: true
        onChosen: {
            if (stars.catalogue.ready)
                Store.chooseStars("catalogue")
            else
                Ui.open(ask)
        }
    }
    // Le téléchargement en cours
    ColumnLayout {
        visible: Store.receiving
        spacing: 8
        Layout.fillWidth: true
        Layout.leftMargin: 32
        Layout.topMargin: 4

        ProgressLine { value: Store.job?.progress ?? 0; label: Tr.t("job.catalogue"); Layout.fillWidth: true }
        RowLayout {
            spacing: 10
            Layout.fillWidth: true
            Txt { text: Tr.percent(Math.floor((Store.job?.progress ?? 0) * 100) / 100); kind: Txt.Strong; wrapMode: Text.NoWrap }
            Txt {
                readonly property var seconds: Store.job?.step.params?.left
                text: !Store.receiving ? "" : Tr.step(Store.job.step) + (seconds ? " · " + Tr.t("catalogue.left", { time: Tr.duration(seconds) }) : "")
                kind: Txt.Muted
                Layout.fillWidth: true
            }
            Btn { text: Tr.t("common.cancel"); small: true; onClicked: Store.cancelJob() }
        }
        Txt { text: Tr.t("catalogue.meanwhile"); kind: Txt.Small; Layout.fillWidth: true }
    }
    Txt { text: Tr.t("catalogue.credit"); kind: Txt.Small; Layout.fillWidth: true; Layout.leftMargin: 32 }
    LinkBtn {
        visible: stars.catalogue.ready && !Store.receiving
        text: Tr.t("catalogue.remove", { size: stars.size })
        Layout.leftMargin: 32
        onClicked: Store.removeCatalogue()
    }
    Component { id: ask; CatalogueDialog { } }
}
