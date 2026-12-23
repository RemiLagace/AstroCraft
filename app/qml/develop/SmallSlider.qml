import QtQuick
import QtQuick.Layouts

// Nom, curseur et valeur sur une ligne.
RowLayout {
    id: line
    property string text
    property real room: 58
    property alias from: range.from
    property alias to: range.to
    property alias stepSize: range.stepSize
    property alias value: range.value
    property string shown
    signal moved(real value)
    signal cleared()

    spacing: 10

    Txt { text: line.text; kind: Txt.Small; Layout.preferredWidth: line.room }
    Range {
        id: range
        label: line.text
        Layout.fillWidth: true
        onMoved: line.moved(value)
        TapHandler { gesturePolicy: TapHandler.DragThreshold; onDoubleTapped: line.cleared() }
    }
    Txt { text: line.shown; font.pixelSize: 13; horizontalAlignment: Text.AlignRight; Layout.preferredWidth: 38 }
}
