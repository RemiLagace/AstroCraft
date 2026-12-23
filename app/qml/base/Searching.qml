import QtQuick
import QtQuick.Layouts

// Recherche en cours : un point qui respire et une phrase.
RowLayout {
    id: searching
    property string text
    spacing: 10

    Rectangle {
        implicitWidth: 10
        implicitHeight: 10
        radius: 5
        color: Theme.accent
        SequentialAnimation on opacity {
            running: searching.visible
            loops: Animation.Infinite
            NumberAnimation { from: 1; to: 0.2; duration: 1200 }
            NumberAnimation { from: 0.2; to: 1; duration: 1200 }
        }
    }
    Txt { text: searching.text; kind: Txt.Muted; Layout.fillWidth: true }
}
