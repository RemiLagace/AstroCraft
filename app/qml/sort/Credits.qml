import QtQuick
import QtQuick.Layouts

// Mentions à citer, pour des images venues d'archives publiques.
ColumnLayout {
    id: credits
    readonly property var names: Store.project?.credits ?? []
    visible: names.length > 0
    spacing: 6

    Txt { text: Tr.t("archive.credits"); kind: Txt.H3 }
    Txt { text: Tr.t("archive.credits.help"); kind: Txt.Small; Layout.fillWidth: true }
    Txt { text: credits.names.join("\n"); kind: Txt.Small; wrapMode: Text.WrapAtWordBoundaryOrAnywhere; Layout.fillWidth: true }
}
