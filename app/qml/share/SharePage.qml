pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Partager : enregistrer l'image finale, et la recette pour la refaire.
Loader {
    id: page
    sourceComponent: Store.built.length ? work : nothing

    Component {
        id: nothing
        Empty {
            title: Tr.t("share.title")
            text: Tr.t("develop.notstacked")
            Btn {
                kind: "primary"
                text: Tr.t("develop.gostack")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("stack")
            }
        }
    }
    Component {
        id: work
        GridLayout {
            columns: Theme.compact && !Theme.landscape ? 1 : 2
            columnSpacing: 0
            rowSpacing: 0

            FinalPhoto {
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.maximumHeight: parent.columns === 1 ? page.height * 0.42 : -1
            }
            Rectangle {
                color: Theme.panel
                Layout.fillHeight: true
                Layout.fillWidth: parent.columns === 1
                Layout.preferredWidth: parent.columns === 1 ? -1 : Math.min(460, page.width * 0.48)

                ScrollPage {
                    anchors.fill: parent
                    margin: Theme.compact ? 16 : 26
                    spacing: 20

                    Txt { text: Tr.t("share.title"); kind: Txt.H1; Layout.fillWidth: true }
                    FormatList { Layout.fillWidth: true }
                    ShareAction { Layout.fillWidth: true }
                    SavedFiles { Layout.fillWidth: true }
                    Credits { Layout.fillWidth: true }
                    RecipeFile { Layout.fillWidth: true }
                }
            }
        }
    }
}
