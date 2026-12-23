import QtQuick

// Texte. Toujours brut : les noms de fichiers viennent du disque.
Text {
    enum Kind { Body, Muted, Small, Strong, H3, H2, H1 }
    property int kind: Txt.Body
    property bool several: false

    onLineCountChanged: several = lineCount > 1
    textFormat: Text.PlainText
    wrapMode: Text.Wrap
    color: kind === Txt.Muted || kind === Txt.Small ? Theme.muted : Theme.text
    lineHeight: !several ? 1 : kind >= Txt.H2 ? 1.1 : 1.2 // l'interligne décentrerait un texte d'une ligne
    font.pixelSize: [15, 14, 13, 15, 15, 17, Theme.compact ? 22 : 26][kind]
    font.weight: kind >= Txt.H3 ? Font.DemiBold : kind === Txt.Strong ? Font.Medium : Font.Normal
    linkColor: Theme.accent
    Accessible.role: kind >= Txt.H3 ? Accessible.Heading : Accessible.StaticText
    Accessible.name: text
}
