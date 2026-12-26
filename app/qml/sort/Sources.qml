pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Dossiers du projet et photos de correction.
Disclosure {
    id: sources
    readonly property var project: Store.project
    readonly property var counts: project?.counts ?? ({})
    readonly property var kinds: ["dark", "flat", "bias"]
    signal add()

    title: Tr.t("sort.sources", { kinds: Tr.list(kinds.map(k => Tr.tn("count." + k, counts[k] ?? 0))) })

    function remove(path) {
        Net.attempt(Net.del(Store.path("/folders"), { path: path })).then(project => {
            if (project === undefined)
                return
            Store.frames = null
            if (project?.counts)
                Store.setProject(project)
            else
                Store.addFolder(null)
        })
    }

    GridLayout {
        columns: Theme.width < 760 ? 1 : 2
        columnSpacing: 40
        rowSpacing: 20
        uniformCellWidths: columns > 1
        Layout.fillWidth: true

        ColumnLayout {
            spacing: 10
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true

            Txt { text: Tr.t("sort.calibration"); kind: Txt.H3; Layout.fillWidth: true }
            Txt { text: Tr.t("sort.calibration.help"); kind: Txt.Muted; Layout.fillWidth: true }
            Facts {
                lines: sources.kinds.map(k => ({ name: Tr.tn("count." + k, sources.counts[k] ?? 0), value: Tr.t("count." + k + ".help") }))
                Layout.fillWidth: true
            }
            Txt {
                visible: (sources.counts.stacked ?? 0) > 0
                text: Tr.tn("count.stacked", sources.counts.stacked ?? 0)
                kind: Txt.Muted
                Layout.fillWidth: true
            }
        }
        ColumnLayout {
            spacing: 10
            Layout.alignment: Qt.AlignTop
            Layout.fillWidth: true

            Txt { text: Tr.t("sort.folders"); kind: Txt.H3; Layout.fillWidth: true }
            Txt { text: Tr.t("sort.folders.help"); kind: Txt.Muted; Layout.fillWidth: true }
            Repeater {
                model: sources.project?.folders ?? []
                RowLayout {
                    id: folder
                    required property string modelData
                    spacing: 8
                    Layout.fillWidth: true
                    Icon { name: "folder"; size: 17; color: Theme.muted }
                    Txt {
                        text: folder.modelData
                        font.pixelSize: 14
                        wrapMode: Text.NoWrap
                        elide: Text.ElideLeft
                        Layout.fillWidth: true
                    }
                    IconBtn {
                        glyph: "close"
                        text: Tr.t("sort.removefolder", { path: folder.modelData })
                        onClicked: sources.remove(folder.modelData)
                    }
                }
            }
            Flow {
                spacing: 10
                Layout.fillWidth: true
                Btn { small: true; glyph: "plus"; text: Tr.t("sort.addfolder"); onClicked: sources.add() }
                Btn { visible: Scope.offered; small: true; glyph: "download"; text: Tr.t("sort.gallery"); onClicked: Store.go("gallery") }
                Btn { small: true; glyph: "archive"; text: Tr.t("sort.archives"); onClicked: Store.go("archives") }
                LinkBtn {
                    visible: (sources.project?.folders ?? []).length > 0
                    text: Tr.t("sort.rescan")
                    onClicked: Store.addFolder(null)
                }
            }
            Credits { Layout.fillWidth: true }
        }
    }
}
