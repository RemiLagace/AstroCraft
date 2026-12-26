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
        const id = Store.projectId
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

        RowLayout {
            id: row
            required property var modelData
            spacing: 4
            Layout.fillWidth: true

            Rectangle { implicitWidth: 2; color: saved.fresh.includes(row.modelData.name) ? Theme.accent : "transparent"; Layout.fillHeight: true }
            ColumnLayout {
                spacing: 1
                Layout.fillWidth: true
                Layout.leftMargin: 8
                Layout.topMargin: 5
                Layout.bottomMargin: 5
                Txt { text: row.modelData.name; font.pixelSize: 14; font.weight: Font.Medium; wrapMode: Text.NoWrap; elide: Text.ElideMiddle; Layout.fillWidth: true }
                Txt {
                    text: [Tr.t("format." + row.modelData.kind), Tr.bytes(row.modelData.size), Tr.date(row.modelData.date)].join(" · ")
                    kind: Txt.Small
                    Layout.fillWidth: true
                }
            }
            IconBtn {
                visible: /\.(jpe?g|png)$/i.test(row.modelData.name)
                glyph: "open"
                text: Tr.t("share.openfile", { name: row.modelData.name })
                onClicked: Api.open(row.modelData.path)
            }
            IconBtn {
                glyph: "download"
                text: Tr.t("share.downloadfile", { name: row.modelData.name })
                onClicked: {
                    if (Device.canShare)
                        return Device.share(row.modelData.path)
                    copy.source = Store.path("/exports/" + encodeURIComponent(row.modelData.name))
                    copy.selectedFile = Api.suggested(row.modelData.name)
                    copy.open()
                }
            }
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
