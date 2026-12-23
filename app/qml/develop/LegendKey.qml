import QtQuick
import QtQuick.Layouts

RowLayout {
    id: key
    property string text
    property bool filled: false
    spacing: 7
    Rectangle {
        implicitWidth: 9
        implicitHeight: 9
        radius: 5
        color: key.filled ? Theme.accent : "transparent"
        border { width: 1.5; color: key.filled ? Theme.accent : Theme.lineStrong }
    }
    Txt { text: key.text; kind: Txt.Small; font.pixelSize: 12 }
}
