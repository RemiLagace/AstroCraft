import QtQuick
import QtQuick.Layouts

// Langue, mode nuit, lieu d'observation et version de l'application.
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
            Select {
                label: Tr.t("settings.language")
                options: Texts.languages.map(l => ({ value: l.code, label: l.name }))
                choice: Tr.language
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
        StarMethod { Layout.fillWidth: true }
        ColumnLayout {
            readonly property bool fast: Store.settings.fast === true
            id: speed
            spacing: 6
            Layout.fillWidth: true

            RowLayout {
                spacing: 12
                Txt { text: Tr.t("speed.title"); kind: Txt.H3; Layout.fillWidth: true }
                Toggle {
                    text: Tr.t("speed.title")
                    on: speed.fast
                    onFlipped: Store.chooseSpeed(!speed.fast)
                }
            }
            Txt { text: Tr.t("speed.help"); kind: Txt.Small; Layout.fillWidth: true }
            Note { visible: speed.fast; text: Tr.t("speed.warning"); Layout.fillWidth: true }
        }
        ColumnLayout {
            spacing: 6
            Layout.fillWidth: true

            RowLayout {
                spacing: 12
                Txt { text: Tr.t("experimental.title"); kind: Txt.H3; Layout.fillWidth: true }
                Toggle {
                    text: Tr.t("experimental.title")
                    on: Store.settings.experimental === true
                    onFlipped: Store.saveSettings({ experimental: !on })
                }
            }
            Txt { text: Tr.t("experimental.help"); kind: Txt.Small; Layout.fillWidth: true }
        }
        ColumnLayout {
            visible: Qt.platform.os === "ios" // ailleurs, aucune sauvegarde de l'appareil ne prend les photos de l'application
            spacing: 6
            Layout.fillWidth: true

            RowLayout {
                spacing: 12
                Txt { text: Tr.t("backup.title"); kind: Txt.H3; Layout.fillWidth: true }
                Toggle {
                    text: Tr.t("backup.title")
                    on: Store.settings.backup_photos === true
                    onFlipped: Store.saveSettings({ backup_photos: !on })
                }
            }
            Txt { text: Tr.t("backup.help"); kind: Txt.Small; Layout.fillWidth: true }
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
        // Aussi au bas de l'accueil, mais sur un téléphone la liste des projets la repousse loin
        ColumnLayout {
            spacing: 4
            Layout.fillWidth: true
            Txt { text: Store.version; kind: Txt.Small; Layout.fillWidth: true }
            LinkBtn { text: Tr.t("licenses.open"); onClicked: Ui.open(licenses) }
        }
    }
    Component { id: rename; RenameDialog { } }
    Component { id: licenses; LicensesDialog { } }
}
