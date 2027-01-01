pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Trier : toutes les photos, gardées ou mises de côté, avec la raison en clair.
Loader {
    id: page
    readonly property var reading: ["scan", "archives", "gallery"] // tâches qui apportent des photos
    readonly property bool scanning: reading.some(kind => Store.jobRunning(kind))
    readonly property bool blank: Store.hasProject && !Store.project.counts.light && !Store.project.counts.stacked && !Store.project.wanted

    // Sans projet, on est en train de quitter cet écran : rien à charger
    sourceComponent: !Store.hasProject ? null : scanning ? scan : !blank ? photos : Follow.mine ? arriving : nothing

    function add() { Ui.open(picker, { done: folder => Store.addFolder(folder) }) }

    Connections {
        target: Store
        function onJobDone(job) {
            if (!page.reading.includes(job.kind))
                return
            if (job.kind === "gallery")
                Gallery.copied(job)
            else if (job.result?.failed)
                Ui.toast(Tr.tn("archive.failed", job.result.failed))
            Folders.nameFromObject()
        }
    }
    Component { id: picker; FolderPicker { } }
    Component { id: scan; Scanning { } }
    Component { id: arriving; Empty { title: Tr.t("gallery.copying"); text: Tr.t("follow.first") } }
    Component { id: photos; PhotoGrid { onWanted: page.add() } }
    Component {
        id: nothing
        Empty {
            title: Tr.t("sort.empty.title")
            text: Tr.t(Store.project?.folders.length ? "sort.empty.none" : "sort.empty.text")
            Txt { // une copie peut n'avoir apporté que des vidéos : dire où elles sont
                visible: text !== ""
                text: (Store.project?.folders ?? []).join("\n")
                kind: Txt.Small
                wrapMode: Text.WrapAnywhere
                horizontalAlignment: Text.AlignHCenter
                Layout.fillWidth: true
            }
            IgnoredNote { Layout.fillWidth: true }
            Btn {
                kind: "primary"
                glyph: "folder"
                text: Tr.t("sort.addfolder")
                Layout.alignment: Qt.AlignHCenter
                onClicked: page.add()
            }
            Btn {
                glyph: "download"
                visible: Scope.offered
                text: Tr.t("sort.gallery")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("gallery")
            }
            Btn {
                glyph: "archive"
                text: Tr.t("sort.archives")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("archives")
            }
            Btn {
                glyph: "telescope"
                visible: Scope.offered
                text: Tr.t("sort.empty.capture")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("capture")
            }
        }
    }
}
