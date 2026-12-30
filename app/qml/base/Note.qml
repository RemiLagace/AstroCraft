import QtQuick
import QtQuick.Layouts

// Remarque : une icône et une phrase.
RowLayout {
    id: note
    property string text
    property string glyph: "warn"
    property color color: Theme.accent
    property bool silent: false // invisible, mais garde sa place : les lecteurs d'écran ne la lisent pas

    spacing: 10

    Icon {
        name: note.glyph
        size: 18
        color: note.color
        Layout.alignment: Qt.AlignTop
    }
    Txt {
        text: note.text
        kind: Txt.Muted
        Accessible.ignored: note.silent
        Layout.fillWidth: true
    }
}
