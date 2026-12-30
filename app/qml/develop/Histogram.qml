pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Répartition de la lumière, du noir au blanc ; à droite, en orange, ce qui n'a plus de détail.
ColumnLayout {
    id: board
    readonly property var bars: Dev.histogram ?? []
    readonly property int whites: 2 // dernières barres, les mêmes que l'orange sur la photo
    // Échelle douce : sans elle, le ciel, de loin le plus étendu, écraserait la nébuleuse
    readonly property real highest: Math.log(1 + Math.max(1, ...bars))
    readonly property real white: bars.slice(-whites).reduce((a, b) => a + b, 0) / Math.max(1, bars.reduce((a, b) => a + b, 0)) * 100
    readonly property string words: white === 0 ? Tr.t("histogram.none")
        : white < 0.1 ? Tr.t("histogram.few", { part: Tr.num(0.1, 1) }) : Tr.t("histogram.white", { part: Tr.num(white, 1) })

    spacing: 4
    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.t("histogram.title") + ", " + words

    RowLayout { // toujours une seule ligne : le curseur, dessous, ne doit pas bouger sous le doigt
        spacing: 8
        Txt { text: Tr.t("histogram.title"); kind: Txt.Strong; wrapMode: Text.NoWrap; elide: Text.ElideRight; Layout.fillWidth: true }
        Txt { objectName: "white"; text: board.words; kind: Txt.Small; wrapMode: Text.NoWrap; color: board.white >= 0.1 ? Theme.text : Theme.muted }
        Toggle {
            text: Tr.t("develop.burnt")
            on: Dev.burnt
            Layout.topMargin: (24 - implicitHeight) / 2 // assez grand pour le doigt, sans épaissir la ligne
            Layout.bottomMargin: Layout.topMargin
            onFlipped: Dev.lookBurnt(!Dev.burnt)
        }
    }
    Rectangle {
        color: "#000000"
        radius: 4
        Layout.fillWidth: true
        Layout.preferredHeight: Theme.compact ? 48 : 72

        Item { // pas un Row : il saute les barres vides, et décalerait les autres
            id: row
            anchors { fill: parent; margins: 3 }
            Repeater {
                model: board.bars.length
                Rectangle {
                    required property int index
                    objectName: "bar"
                    x: index * width
                    width: row.width / board.bars.length
                    height: row.height * Math.log(1 + (board.bars[index] ?? 0)) / board.highest
                    y: row.height - height
                    color: index >= board.bars.length - board.whites ? Theme.burnt : Theme.muted
                }
            }
        }
    }
    Item { // l'aide, ou l'avertissement à la même place
        visible: !Theme.compact
        implicitHeight: Math.max(help.implicitHeight, warning.implicitHeight)
        Layout.fillWidth: true
        Txt {
            id: help
            width: parent.width
            opacity: warning.shown ? 0 : 1
            text: Tr.t("histogram.help")
            kind: Txt.Small
            Accessible.ignored: warning.shown
        }
        BurntNote { id: warning; width: parent.width }
    }
}
