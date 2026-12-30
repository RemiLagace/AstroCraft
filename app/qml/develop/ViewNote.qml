import QtQuick
import QtQuick.Layouts

// Ce que montre l'image quand ce n'est pas le résultat final, ou pourquoi elle manque.
Rectangle {
    id: note
    property real most: 600
    property bool brief: false // seulement le lien, pour laisser la place à la loupe
    readonly property string words: Dev.error ? Net.errorText(Dev.error) : Dev.comparing ? Tr.t("develop.before")
        : ["glow", "mask", "burnt"].includes(Dev.seen) ? Tr.t("develop." + Dev.seen + ".viewing") : Dev.view ? Tr.t("develop.viewing", { step: Tr.t("node." + Dev.view) }) : ""

    visible: words !== ""
    width: Math.min(row.implicitWidth + 32, most)
    height: row.implicitHeight + 12
    radius: Theme.radius
    color: Theme.glass

    RowLayout {
        id: row
        anchors { fill: parent; leftMargin: 16; rightMargin: 16 }
        spacing: 14
        Txt {
            visible: !note.brief || !link.visible
            text: note.words
            font.pixelSize: 14
            Layout.fillWidth: true
            Layout.maximumWidth: Math.ceil(implicitWidth) // arrondi vers le bas, le dernier mot passerait à la ligne
        }
        LinkBtn {
            id: link
            visible: Dev.seen !== "" && !Dev.error && !Dev.comparing
            text: Tr.t("develop.viewfinal")
            onClicked: Dev.look(Dev.seen)
        }
    }
}
