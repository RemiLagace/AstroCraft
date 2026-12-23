pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Un ensemble de fichiers qui vont ensemble, avec le choix des filtres et du nombre de photos.
Rectangle {
    id: card
    required property var found
    readonly property bool stack: found.kind === "exposures"
    readonly property bool narrow: Theme.width < 760
    readonly property int most: Math.max(...found.filters.map(f => f.count))
    readonly property var used: found.filters.filter(f => chosen.includes(f.name))
    readonly property int files: used.reduce((n, f) => n + Math.min(f.count, limit), 0)
    property var chosen: found.filters.filter(f => f.chosen).map(f => f.name)
    // Certaines caméras donnent 140 Mo par photo : on en propose moins d'emblée
    property int limit: found.filters[0].bytes > 6e7 ? 5 : Archives.info.per_filter
    property bool busy: false

    function days() { // à midi, le jour reste le même dans tous les fuseaux
        const both = [found.date, found.date_end].filter((d, i, all) => d && all.indexOf(d) === i)
        return both.map(d => Tr.date(d + "T12:00:00", false)).join(" – ")
    }
    function size() {
        if (!used.every(f => f.bytes !== null))
            return Tr.t("archive.size.unknown")
        return Tr.bytes(used.reduce((n, f) => n + Math.min(f.count, limit) * f.bytes, 0))
    }

    implicitHeight: grid.implicitHeight
    radius: 10
    color: Theme.panel
    border.color: Theme.line
    clip: true
    Accessible.role: Accessible.Grouping
    Accessible.name: found.telescope

    GridLayout {
        id: grid
        width: parent.width
        columns: card.narrow ? 1 : 2
        columnSpacing: 0
        rowSpacing: 0

        Rectangle {
            color: "#000000"
            Layout.preferredWidth: card.narrow ? -1 : 300
            Layout.fillWidth: card.narrow
            Layout.fillHeight: true
            Layout.minimumHeight: card.narrow ? 180 : 220
            Layout.margins: 1

            Photo {
                anchors.fill: parent
                cover: true
                source: card.found.preview ? "archives/preview/" + card.found.id : ""
                alt: Tr.t("archive.preview", { name: card.found.title })
            }
            Rectangle {
                anchors { left: parent.left; bottom: parent.bottom; margins: 10 }
                width: kindText.implicitWidth + 20
                height: 26
                radius: 6
                color: card.stack ? Theme.accent : Theme.glass
                Txt {
                    id: kindText
                    anchors.centerIn: parent
                    text: Tr.t(card.stack ? "archive.kind.exposures" : "archive.kind.finished")
                    color: card.stack ? Theme.inkOnAccent : Theme.text
                    font.pixelSize: 13
                    font.weight: Font.DemiBold
                }
            }
        }
        ColumnLayout {
            spacing: 12
            Layout.fillWidth: true
            Layout.margins: Theme.compact ? 14 : 20

            Txt { text: card.found.telescope; kind: Txt.H2; Layout.fillWidth: true }
            Txt {
                text: [[card.found.title, card.found.instrument, card.found.place].filter(Boolean).join(" · "), card.days()].filter(Boolean).join("\n")
                kind: Txt.Muted
                Layout.fillWidth: true
            }
            Flow {
                spacing: 18
                Layout.fillWidth: true
                Repeater {
                    model: card.found.filters
                    Check {
                        id: filter
                        required property var modelData
                        text: Archives.filterName(modelData)
                        help: Theme.compact ? "" : Tr.t("archive.original", { name: modelData.original })
                        side: card.stack ? Tr.t("archive.filter.photos", { n: modelData.count, time: Tr.exposure(modelData.exposure) })
                            : modelData.exposure ? Tr.exposure(modelData.exposure) : ""
                        on: card.chosen.includes(modelData.name)
                        onFlipped: on => card.chosen = on ? card.chosen.concat([modelData.name]) : card.chosen.filter(n => n !== filter.modelData.name)
                    }
                }
            }
            RowLayout {
                visible: card.stack && card.most > 5
                spacing: 10
                Txt { text: Tr.t("archive.limit"); font.pixelSize: 14 }
                Select {
                    label: Tr.t("archive.limit")
                    options: [5, Archives.info.per_filter, 25, 50, Archives.info.max_per_filter]
                        .filter((n, i, all) => i < 2 || all[i - 1] < card.most).map(n => ({ value: n, label: Tr.num(n) }))
                    choice: card.limit
                    Layout.preferredWidth: 90
                    onChosen: value => card.limit = value
                }
            }
            Flow {
                spacing: 16
                Layout.fillWidth: true
                Btn {
                    id: get
                    kind: "primary"
                    glyph: "download"
                    text: Tr.t("archive.download")
                    enabled: card.files > 0 && !card.busy
                    onClicked: {
                        card.busy = true
                        Archives.download(card.found, card.chosen, card.limit).then(() => { if (card) card.busy = false })
                    }
                }
                Txt {
                    text: card.size() + " · " + Tr.tn(card.stack ? "count.photos" : "archive.images", card.files)
                    kind: Txt.Strong
                    height: get.height
                    verticalAlignment: Text.AlignVCenter
                }
            }
            Txt {
                text: Tr.t("archive.credit", { credit: card.found.credit }) + " " + Tr.t(card.found.license ? "archive.license.noncommercial" : "archive.license.free")
                kind: Txt.Small
                Layout.fillWidth: true
            }
        }
    }
}
