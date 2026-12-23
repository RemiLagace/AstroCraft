import QtQuick
import QtQuick.Layouts

// Langue, mode nuit et lieu d'observation.
AppDialog {
    id: dialog
    title: Tr.has("settings.title") ? Tr.t("settings.title") : Application.name

    ScrollPage {
        anchors.fill: parent
        implicitHeight: contentHeight
        margin: 20
        spacing: 22

        ColumnLayout {
            spacing: 8
            Txt { text: Tr.t("settings.language"); kind: Txt.H3 }
            Choice {
                label: Tr.t("settings.language")
                options: Texts.languages.map(l => ({ value: l.code, label: l.name }))
                value: Tr.language
                Layout.fillWidth: true
                onChosen: code => {
                    Texts.choose(code)
                    Store.saveSettings({ language: code })
                }
            }
        }
        RowLayout {
            spacing: 12
            Txt { text: Tr.t("night.toggle"); Layout.fillWidth: true }
            Toggle {
                text: Tr.t("night.toggle")
                on: Theme.night
                onFlipped: Store.saveSettings({ night: !Theme.night })
            }
        }
        Btn {
            visible: Store.hasProject
            text: Tr.t("project.name")
            glyph: "pencil"
            onClicked: Ui.open(rename)
        }
        Disclosure {
            title: Tr.t("location.title")
            Layout.fillWidth: true
            PlaceForm {
                Layout.fillWidth: true
                onSaved: dialog.close()
            }
        }
    }
    Component { id: rename; RenameDialog { } }
}
