pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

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
    AbstractButton { // l'étape à corriger est hors de l'écran : le « ! » attend au bord, de son côté
        id: alert
        objectName: "alertEdge"
        readonly property int at: Dev.burntStep === "" ? -1 : list.model.indexOf(Dev.burntStep)
        readonly property real from: at * (100 + list.spacing) - list.contentX // les tuiles ont toutes la même largeur
        readonly property bool before: from < -50
        visible: at >= 0 && (before || from > list.width - 50)
        anchors.verticalCenter: list.verticalCenter
        x: before ? 0 : strip.width - width
        width: 48
        height: 48
        text: Dev.title(Dev.burntStep || "tone") + ", " + Tr.t("develop.burnt.short")
        Accessible.name: text
        onClicked: Dev.select(Dev.burntStep)
        background: AlertMark { anchors.centerIn: parent; width: 34; height: 34 }
    }
}
