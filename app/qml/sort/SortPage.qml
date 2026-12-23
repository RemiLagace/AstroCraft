pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Trier : toutes les photos, gardées ou mises de côté, avec la raison en clair.
Loader {
    id: page
    readonly property bool scanning: Store.jobRunning("scan") || Store.jobRunning("archives")
    readonly property bool blank: Store.project !== null && !Store.project.counts.light && !Store.project.counts.stacked && !Store.project.wanted

    sourceComponent: scanning ? scan : blank ? nothing : photos

    function add() { Ui.open(picker, { done: folder => Store.addFolder(folder) }) }

    Connections {
        target: Store
        function onJobDone(job) {
            if (!["scan", "archives"].includes(job.kind))
                return
            if (job.result?.failed)
                Ui.toast(Tr.tn("archive.failed", job.result.failed))
            Folders.nameFromObject()
        }
    }
    Component { id: picker; FolderPicker { } }
    Component { id: scan; Scanning { } }
    Component { id: photos; PhotoGrid { onWanted: page.add() } }
    Component {
        id: nothing
        Empty {
            title: Tr.t("sort.empty.title")
            text: Tr.t(Store.project?.folders.length ? "sort.empty.none" : "sort.empty.text")
            IgnoredNote { Layout.fillWidth: true }
            Btn {
                kind: "primary"
                glyph: "folder"
                text: Tr.t("sort.addfolder")
                Layout.alignment: Qt.AlignHCenter
                onClicked: page.add()
            }
            Btn {
                glyph: "archive"
                text: Tr.t("sort.archives")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("archives")
            }
            Btn {
                glyph: "telescope"
                text: Tr.t("sort.empty.capture")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("capture")
            }
        }
    }
}
