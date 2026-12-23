import QtQuick
import QtQuick.Layouts

// Ce que montre l'image quand ce n'est pas le résultat final, ou pourquoi elle manque.
Rectangle {
    id: note
    property real most: 600
    readonly property string words: Dev.error ? Net.errorText(Dev.error) : Dev.comparing ? Tr.t("develop.before")
        : Dev.seen === "glow" ? Tr.t("develop.glow.viewing") : Dev.view ? Tr.t("develop.viewing", { step: Tr.t("node." + Dev.view) }) : ""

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
            text: note.words
            font.pixelSize: 14
            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth
        }
        LinkBtn {
            visible: Dev.seen !== "" && !Dev.error && !Dev.comparing
            text: Tr.t("develop.viewfinal")
            onClicked: Dev.look(Dev.seen)
        }
    }
}
