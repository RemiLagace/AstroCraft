pragma ComponentBehavior: Bound
import QtQuick

// Les étapes sur un téléphone : une bande qui défile sous le pouce.
Rectangle {
    id: strip
    property bool flat: false
    implicitHeight: flat ? 66 : 96
    color: Theme.panel
    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.t("develop.chain")

    Rectangle { width: parent.width; height: 1; color: Theme.line }
    ListView {
        id: list
        anchors { fill: parent; topMargin: 6; bottomMargin: 5 }
        orientation: ListView.Horizontal
        model: ["styles"].concat(Dev.chain)
        spacing: 6
        leftMargin: 8
        rightMargin: 8
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        currentIndex: model.indexOf(Dev.node)
        highlightFollowsCurrentItem: true
        highlightMoveDuration: 180
        preferredHighlightBegin: 8
        preferredHighlightEnd: width - 8
        highlightRangeMode: ListView.ApplyRange

        delegate: ChainNode {
            required property string modelData
            node: modelData
            slim: true
            flat: strip.flat
            width: 100
            height: ListView.view.height
        }
    }
}
