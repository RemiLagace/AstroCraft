pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Archives publiques : chercher un objet, voir ce que de vrais observatoires en ont, télécharger.
ScrollPage {
    id: page
    spacing: 14
    Component.onCompleted: Archives.load()

    Txt { text: Tr.t("archive.title"); kind: Txt.H1; Layout.fillWidth: true }
    Txt { text: Tr.t("archive.help"); kind: Txt.Muted; Layout.fillWidth: true }
    RowLayout {
        spacing: 10
        Layout.fillWidth: true

        Input {
            id: field
            text: Archives.query
            label: Tr.t("archive.search")
            placeholderText: Tr.t("archive.search.example")
            maximumLength: 80
            inputMethodHints: Qt.ImhNoPredictiveText
            Layout.fillWidth: true
            onAccepted: Archives.start(text)
        }
        Btn { kind: "primary"; text: Tr.t("archive.go"); onClicked: Archives.start(field.text) }
    }
    Flow {
        spacing: 8
        Layout.fillWidth: true

        Txt { text: Tr.t("archive.ideas"); kind: Txt.Muted; height: Theme.compact ? 44 : 34; verticalAlignment: Text.AlignVCenter }
        Repeater {
            model: Archives.info?.suggestions ?? []
            Btn {
                required property var modelData
                small: true
                text: Tr.named(modelData.name, modelData.id)
                onClicked: {
                    field.text = modelData.id
                    Archives.start(modelData.id)
                }
            }
        }
    }
    Txt { text: Tr.t("archive.privacy"); kind: Txt.Small; Layout.fillWidth: true }
    Note {
        visible: Archives.unknown !== null
        text: Archives.unknown ? Net.errorText(Archives.unknown) : ""
        Layout.fillWidth: true
        Layout.topMargin: 16
    }
    Repeater {
        model: Archives.query !== "" && !Archives.unknown ? Archives.info?.sources ?? [] : []
        ArchiveSource {
            required property var modelData
            source: modelData.id
            Layout.fillWidth: true
            Layout.topMargin: 18
        }
    }
}
