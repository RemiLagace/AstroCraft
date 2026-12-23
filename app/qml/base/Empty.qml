import QtQuick
import QtQuick.Layouts

// Écran sans contenu : une phrase et une action.
ScrollPage {
    id: empty
    property string title
    property string text
    property string glyph
    default property alias actions: column.data

    maxWidth: 560
    margin: Theme.rail ? 20 : Theme.compact ? 28 : 72

    ColumnLayout {
        id: column
        spacing: 18
        Layout.fillWidth: true

        Icon {
            visible: empty.glyph !== ""
            name: empty.glyph
            size: 44
            color: Theme.accent
            Layout.alignment: Qt.AlignHCenter
        }
        Txt {
            text: empty.title
            kind: Txt.H1
            horizontalAlignment: Text.AlignHCenter
            Layout.fillWidth: true
        }
        Txt {
            visible: text !== ""
            text: empty.text
            color: Theme.muted
            horizontalAlignment: Text.AlignHCenter
            Layout.fillWidth: true
        }
    }
}
