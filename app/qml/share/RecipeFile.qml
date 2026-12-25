import QtQuick
import QtQuick.Layouts

// La recette, dans un petit fichier.
ColumnLayout {
    spacing: 10

    Rectangle { implicitHeight: 1; color: Theme.line; Layout.fillWidth: true; Layout.bottomMargin: 8 }
    Txt { text: Tr.t("share.recipe"); kind: Txt.H2; Layout.fillWidth: true }
    Txt { text: Tr.t("share.recipe.help"); font.pixelSize: 14; Layout.fillWidth: true }
    Note { visible: Store.settings.fast === true; text: Tr.t("speed.warning"); Layout.fillWidth: true }
    Txt { text: Tr.t("share.recipe.privacy"); kind: Txt.Muted; Layout.fillWidth: true }
    Btn {
        glyph: "download"
        text: Tr.t("share.recipe.download")
        // La recette du moteur doit contenir le tout dernier réglage
        onClicked: Recipe.flush().then(() => {
            copy.source = Store.path("/recipe")
            copy.selectedFile = Api.suggested(Store.project.name + ".json")
            copy.open()
        })
    }
    SaveCopy { id: copy }
}
