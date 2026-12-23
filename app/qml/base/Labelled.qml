import QtQuick
import QtQuick.Layouts

// Un nom au-dessus d'un champ.
ColumnLayout {
    id: labelled
    property string text
    spacing: 4

    Txt { text: labelled.text; kind: Txt.Muted; Layout.fillWidth: true }
}
