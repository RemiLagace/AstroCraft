import QtQuick
import QtQuick.Layouts

// Lecture ou téléchargement en cours.
Empty {
    title: Tr.t({ archives: "archive.downloading", gallery: "gallery.copying" }[Store.job?.kind] ?? "sort.scanning")

    ProgressLine { value: Store.job?.progress ?? 0; label: parent.title ?? ""; Layout.fillWidth: true }
    Txt {
        text: Store.job ? Tr.step(Store.job.step) : ""
        kind: Txt.Muted
        horizontalAlignment: Text.AlignHCenter
        Layout.fillWidth: true
    }
    Btn { text: Tr.t("common.cancel"); Layout.alignment: Qt.AlignHCenter; onClicked: Store.cancelJob() }
}
