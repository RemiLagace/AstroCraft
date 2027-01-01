pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Photos d'un même objet, avec le choix des sortes de fichiers à copier.
Rectangle {
    id: card
    required property var found
    readonly property bool narrow: Theme.width < 760
    readonly property var used: found.kinds.filter(k => chosen.includes(k.name))
    property var chosen: found.kinds.filter(k => k.chosen).map(k => k.name)
    property bool busy: false
    // Le Soleil et la Lune ne s'empilent pas ici
    readonly property bool followable: found.kinds.some(k => k.name === "photos") && !Gallery.bright(found)

    function sum(key) { return used.reduce((n, k) => n + k[key], 0) }

    implicitHeight: grid.implicitHeight
    radius: 10
    color: Theme.panel
    border.color: Theme.line
    clip: true
    Accessible.role: Accessible.Grouping
    Accessible.name: name.text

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
                source: card.found.preview ? "gallery/preview/" + card.found.id : ""
                alt: Tr.t("archive.preview", { name: name.text })
            }
        }
        ColumnLayout {
            spacing: 12
            Layout.fillWidth: true
            Layout.margins: Theme.compact ? 14 : 20

            Txt { id: name; text: Gallery.title(card.found); kind: Txt.H2; Layout.fillWidth: true }
            Txt { text: Tr.date(card.found.date); kind: Txt.Muted; Layout.fillWidth: true }
            Repeater {
                model: card.found.kinds
                Check {
                    id: kind
                    required property var modelData
                    text: Tr.t("gallery.kind." + modelData.name) + " (" + Tr.num(modelData.count) + ")"
                    help: Tr.t("gallery.kind." + modelData.name + ".help")
                    on: card.chosen.includes(modelData.name)
                    Layout.fillWidth: true
                    onFlipped: on => card.chosen = on ? card.chosen.concat([modelData.name]) : card.chosen.filter(n => n !== kind.modelData.name)
                }
            }
            Note { visible: Gallery.bright(card.found); text: Tr.t("gallery.bright"); Layout.fillWidth: true }
            Flow {
                spacing: 16
                Layout.fillWidth: true
                Btn {
                    id: get
                    kind: "primary"
                    glyph: "download"
                    text: Tr.t(Store.hasProject ? "gallery.copy.here" : "gallery.copy")
                    enabled: card.used.length > 0 && !card.busy && !Follow.follows(card.found)
                    onClicked: {
                        card.busy = true
                        Gallery.copy(card.found, card.chosen).then(() => { if (card) card.busy = false })
                    }
                }
                Btn {
                    visible: card.followable
                    glyph: "telescope"
                    text: Tr.t(Follow.joins(card.found) ? "follow.start" : "follow.start.new")
                    enabled: !card.busy && !Follow.follows(card.found)
                    onClicked: {
                        card.busy = true
                        Follow.start(card.found).then(() => { if (card) card.busy = false })
                    }
                }
                Txt {
                    text: Tr.bytes(card.sum("bytes")) + " · " + Tr.tn("gallery.files", card.sum("count"))
                    kind: Txt.Strong
                    height: get.height
                    verticalAlignment: Text.AlignVCenter
                }
            }
            Txt { visible: card.followable; text: Tr.t("follow.start.help"); kind: Txt.Muted; Layout.fillWidth: true }
        }
    }
}
