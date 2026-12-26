import QtQuick
import QtQuick.Layouts

// Regarder autre chose que l'image depuis les réglages d'une étape : la lueur enlevée, le masque des étoiles.
ColumnLayout {
    id: row
    property string text
    property string help
    property bool on: false
    signal flipped

    spacing: 4

    RowLayout {
        Layout.fillWidth: true
        Txt { text: row.text; kind: Txt.Strong; Layout.fillWidth: true }
        Toggle { text: row.text; on: row.on; onFlipped: row.flipped() }
    }
    Txt { text: row.help; kind: Txt.Small; Layout.fillWidth: true }
}
