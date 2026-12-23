pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// La chaîne visible des étapes, sur un ordinateur : la nébuleuse en haut, les étoiles en bas,
// réunies à la fin.
Rectangle {
    id: board
    readonly property var ids: Dev.chain
    readonly property int split: ids.indexOf("stars")
    readonly property int pad: 12
    readonly property int gap: 12
    readonly property int tall: 112
    readonly property real span: Math.max(width, 1240)
    readonly property real wide: (span - 2 * pad - gap * (ids.length - 1)) / Math.max(1, ids.length)

    implicitHeight: 176
    color: Theme.panel
    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.t("develop.chain")

    function leftOf(i) { return pad + i * (wide + gap) }
    /// Les étapes à deux fils (tout, au début ; étoiles, à la fin) sont centrées entre les deux.
    function topOf(i) { return i < 4 || i === split ? 20 : 8 }

    Rectangle { width: parent.width; height: 1; color: Theme.line; z: 1 }
    Flickable {
        id: flick
        width: parent.width
        height: 146
        contentWidth: board.span
        contentHeight: height
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        ScrollBar.horizontal: Scroller { }

        ChainWires { chain: board; anchors.fill: parent }
        Repeater {
            model: board.ids
            ChainNode {
                required property string modelData
                required property int index
                node: modelData
                x: board.leftOf(index)
                y: board.topOf(index)
                width: board.wide
                height: board.tall
                onActiveFocusChanged: {
                    if (activeFocus)
                        flick.contentX = Math.max(0, Math.min(x - 12, board.span - flick.width))
                }
            }
        }
        Rectangle {
            x: (board.leftOf(4) + board.leftOf(board.split) - board.gap - width) / 2
            y: 124
            width: lane.implicitWidth + 28
            height: 20
            radius: 10
            color: Theme.panel
            border.color: Theme.lineStrong
            Txt { id: lane; anchors.centerIn: parent; text: Tr.t("develop.starlane"); kind: Txt.Small; font.pixelSize: 12 }
        }
    }
    RowLayout {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 16; rightMargin: 16; bottomMargin: 7 }
        spacing: 20
        LegendKey { text: Tr.t("state.fresh"); filled: true }
        LegendKey { text: Tr.t("state.reused") }
        Item { Layout.fillWidth: true }
        Txt {
            readonly property int fresh: Object.values(Dev.states).filter(s => s === "fresh").length
            text: Dev.ms < 0 ? "" : fresh ? Tr.tn("develop.computed", fresh, { ms: Dev.ms }) : Tr.t("develop.allcached")
            kind: Txt.Small
            font.pixelSize: 12
        }
    }
}
