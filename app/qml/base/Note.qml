import QtQuick
import QtQuick.Layouts

// Remarque : une icône et une phrase.
RowLayout {
    id: note
    property string text
    property string glyph: "warn"

    spacing: 10

    Icon {
        name: note.glyph
        size: 18
        color: Theme.accent
        Layout.alignment: Qt.AlignTop
    }
    Txt {
        text: note.text
        kind: Txt.Muted
        Layout.fillWidth: true
    }
}
