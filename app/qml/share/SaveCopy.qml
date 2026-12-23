import QtQuick.Dialogs

// Enregistre une copie d'un fichier du projet à l'endroit choisi.
FileDialog {
    property string source // chemin d'API

    fileMode: FileDialog.SaveFile
    onAccepted: Api.save(source, selectedFile, ok => {
        if (ok)
            Ui.toast(Tr.t("share.done"))
        else
            Ui.toast(Tr.t("err.save_failed"), { error: true })
    })
}
