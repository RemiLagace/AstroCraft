pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

// La grille des photos. Seules les lignes visibles existent : des milliers de photos restent fluides.
ListView {
    id: grid
    signal wanted()
    readonly property real inner: width - 2 * Theme.gap
    readonly property int across: Math.max(2, Math.floor((inner + 12) / (Theme.compact ? 172 : 212)))
    readonly property real cell: (inner + 12) / across
    property var lines: []
    property string shape: ""

    function relayout() {
        const next = Sorting.rows(across)
        const key = JSON.stringify(next)
        if (key === shape)
            return
        shape = key
        const at = contentY
        lines = next
        contentY = Math.max(originY, Math.min(at, originY + contentHeight - height))
    }

    clip: true
    cacheBuffer: 600
    boundsBehavior: Flickable.StopAtBounds
    model: lines
    onAcrossChanged: relayout()
    Component.onCompleted: Net.attempt(Store.framesOnce()).then(() => relayout())
    ScrollBar.vertical: Scroller { }

    Connections {
        target: Sorting
        function onLightsChanged() { grid.relayout() }
        function onOnlyAsideChanged() { grid.relayout() }
    }
    Connections {
        target: Store
        function onProjectChanged() { if (Store.project && !Store.frames) Net.attempt(Store.loadFrames()) }
    }
    FocusFollower { view: grid }
    Wheel { view: grid }

    header: SortHeader {
        x: Theme.gap
        width: grid.inner
        nothing: Sorting.onlyAside && Store.frames !== null && !grid.count
        onAdd: grid.wanted()
    }
    footer: Item { width: 1; height: 24 }

    delegate: Item {
        id: line
        required property var modelData
        width: grid.width
        height: content.height

        Loader {
            id: content
            x: Theme.gap
            width: grid.inner
            sourceComponent: line.modelData.filter !== "" ? title : tiles
        }
        Component { id: title; GroupTitle { filter: line.modelData.filter } }
        Component {
            id: tiles
            Row {
                spacing: 12
                bottomPadding: 12
                Repeater {
                    model: line.modelData.ids
                    FrameTile {
                        required property string modelData
                        frameId: modelData
                        width: grid.cell - 12
                        onEnlarged: Ui.open(viewer, { frameId: modelData })
                    }
                }
            }
        }
    }
    Component { id: viewer; FrameViewer { } }
}
