pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Ce qu'une archive a trouvé : trois ensembles d'abord, le reste sur demande.
ColumnLayout {
    id: section
    property string source
    readonly property var result: Archives.results[source] ?? null
    readonly property var sets: result?.sets ?? []
    property bool all: false

    spacing: 12

    Txt { text: Tr.t("source." + section.source); kind: Txt.H2; Layout.fillWidth: true }
    Txt { text: Tr.t("source." + section.source + ".help"); kind: Txt.Muted; Layout.fillWidth: true }
    Searching { visible: section.result === null; text: Tr.t("archive.searching"); Layout.fillWidth: true }
    Note {
        visible: Boolean(section.result?.error)
        text: section.result?.error ? Net.errorText(section.result.error) : ""
        Layout.fillWidth: true
    }
    Btn {
        visible: Boolean(section.result?.error)
        text: Tr.t("common.retry")
        onClicked: Archives.ask(section.source)
    }
    Txt {
        visible: Boolean(section.result?.sets) && !section.sets.length
        text: Tr.t("archive.none")
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    Repeater {
        model: section.all ? section.sets : section.sets.slice(0, 3)
        ArchiveSet {
            required property var modelData
            found: modelData
            Layout.fillWidth: true
        }
    }
    LinkBtn {
        visible: !section.all && section.sets.length > 3
        text: Tr.tn("archive.more", section.sets.length - 3)
        onClicked: section.all = true
    }
}
