pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Fichiers déjà enregistrés : ouvrir, ou en garder une copie ailleurs.
ColumnLayout {
    id: saved
    property var files: []
    property var fresh: [] // noms du dernier enregistrement
    readonly property string folder: files.length ? files[0].path.slice(0, -files[0].name.length - 1) : ""

    visible: files.length > 0
    spacing: 6
    Component.onCompleted: load()

    function load() {
        if (!Store.project) // revenu à l'accueil pendant une suppression
            return
        const id = Store.projectId
        Device.restoreLeftovers(Store.project.path + "/exports")
        Net.attempt(Net.get(Store.path("/exports"))).then(found => {
            if (!saved || !found || id !== Store.projectId)
                return
            files = Sharing.ordered(found).slice(0, 40)
        })
    }
    Connections {
        target: Store
        function onJobDone(job) {
            if (job.kind !== "export" || job.state !== "done")
                return
            saved.fresh = (job.result ?? []).map(f => f.name)
            Ui.announce(Tr.t("share.done"))
            saved.load()
        }
    }

    Txt { text: Tr.t(saved.fresh.length ? "share.done" : "share.files"); kind: Txt.H2; Layout.fillWidth: true }
    Txt { visible: Sharing.inAlbum; text: Tr.t("share.album"); kind: Txt.Muted; Layout.fillWidth: true }
    Repeater {
        model: saved.files

        SavedFile {
            required property var modelData
            file: modelData
            fresh: saved.fresh.includes(modelData.name)
            Layout.fillWidth: true
            onDownload: {
                if (Device.canShare)
                    return Device.share(modelData.path)
                copy.source = Store.path("/exports/" + encodeURIComponent(modelData.name))
                copy.selectedFile = Api.suggested(modelData.name)
                copy.open()
            }
            onRemove: Sharing.remove(modelData).then(done => {
                if (!done || !saved)
                    return
                Ui.announce(Tr.t("share.deleted", { name: modelData.name }))
                saved.load()
            })
        }
    }
    LinkBtn {
        visible: !Gallery.phone // dossier privé, qu'aucune autre application ne peut ouvrir
        text: Tr.t("share.folder") + " " + saved.folder
        Layout.fillWidth: true
        onClicked: Api.open(saved.folder)
    }
    SaveCopy { id: copy }
}
