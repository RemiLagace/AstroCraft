pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts

// Accueil : les grands choix, projets récents, ouverture d'une recette.
ScrollPage {
    id: page
    property var projects: null
    readonly property bool wide: Theme.width >= 900
    readonly property bool experimental: Store.settings.experimental === true // choix du télescope

    margin: Theme.compact ? 16 : 48
    spacing: Theme.compact ? 24 : 40
    Component.onCompleted: list()

    Txt { text: Tr.t("home.title"); kind: Txt.H1; Layout.fillWidth: true }

    GridLayout {
        columns: Theme.width >= 1100 && page.experimental ? 5 : Theme.width >= 640 ? 2 : 1
        columnSpacing: 16
        rowSpacing: Theme.compact ? 10 : 16
        uniformCellWidths: true
        uniformCellHeights: columns > 1
        Layout.fillWidth: true

        ChoiceCard { glyph: "folder"; topic: "photos"; onClicked: page.fromFolder() }
        ChoiceCard { visible: page.experimental; glyph: "download"; topic: "gallery"; onClicked: Store.go("gallery", null) }
        ChoiceCard { visible: page.experimental; glyph: "telescope"; topic: "telescope"; onClicked: Store.go("capture", null) }
        ChoiceCard { visible: page.experimental; glyph: "simulator"; topic: "simulator"; onClicked: Scope.trySimulator() }
        ChoiceCard { glyph: "archive"; topic: "archives"; onClicked: Store.go("archives", null) }
    }
    GridLayout {
        columns: page.wide ? 2 : 1
        columnSpacing: 48
        rowSpacing: 28
        Layout.fillWidth: true

        RecentProjects {
            projects: page.projects
            onRemoved: page.list()
            Layout.fillWidth: true
            Layout.preferredWidth: 7
            Layout.alignment: Qt.AlignTop
        }
        ColumnLayout {
            spacing: 12
            Layout.fillWidth: true
            Layout.preferredWidth: 5
            Layout.alignment: Qt.AlignTop

            Txt { text: Tr.t("home.recipe"); kind: Txt.H2; Layout.fillWidth: true }
            Txt { text: Tr.t("home.recipe.help"); kind: Txt.Muted; Layout.fillWidth: true }
            Btn {
                glyph: "file"
                text: Tr.t("home.recipe.open")
                Layout.maximumWidth: parent.width
                onClicked: file.open()
            }
        }
    }
    Txt { text: Store.version; kind: Txt.Small; Layout.fillWidth: true }

    function list() { return Net.attempt(Net.get("projects")).then(found => projects = found ?? []) }
    function fromFolder() {
        Ui.open(picker, { done: folder => {
            Net.attempt(Store.createProject(Folders.niceName(folder))).then(project => {
                if (!project)
                    return
                Folders.autoNamed = project.id
                Store.addFolder(folder).then(() => Store.go("sort"))
            })
        } })
    }
    Component { id: picker; FolderPicker { } }
    FileDialog {
        id: file
        title: Tr.t("home.recipe.open")
        nameFilters: ["AstroCraft (*.json *.jpg *.jpeg *.png *.tif *.tiff)"]
        onAccepted: Store.openRecipe(selectedFile)
    }
}
