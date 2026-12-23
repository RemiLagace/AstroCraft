import QtQuick
import QtQuick.Layouts

GridLayout {
    id: head
    property bool running: false
    readonly property var heavy: Store.project?.heavy
    readonly property bool ready: heavy?.ready ?? false
    readonly property string topic: running ? "stack.running" : ready ? "stack.ready" : "stack"

    columns: Theme.width < 640 ? 1 : 2
    columnSpacing: 24
    rowSpacing: 12

    ColumnLayout {
        spacing: 5
        Layout.fillWidth: true
        Txt { text: Tr.t(head.topic === "stack" ? "stack.title" : head.topic); kind: Txt.H1; Layout.fillWidth: true }
        Txt { text: Tr.t(head.topic + ".help"); kind: Txt.Muted; Layout.fillWidth: true }
    }
    Btn {
        visible: !head.running
        kind: "primary"
        text: Tr.t(head.ready ? "stack.next" : Store.built.length ? "stack.update" : "stack.start")
        glyphAfter: head.ready ? "right" : ""
        enabled: head.ready || !head.heavy?.error
        Layout.fillWidth: parent.columns === 1
        onClicked: head.ready ? Store.go("develop") : Store.build()
    }
}
