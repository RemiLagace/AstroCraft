pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

// Infobulle d'une commande. Elle répète un texte déjà accessible autrement : rien n'en dépend.
Loader {
    id: tip
    property string text
    property bool shown: false

    active: shown && text !== ""
    sourceComponent: ToolTip {
        text: tip.text
        visible: true
        delay: 600
        padding: 8
        contentItem: Txt {
            text: tip.text
            kind: Txt.Small
            color: Theme.text
            width: Math.min(implicitWidth, 320)
        }
        background: Rectangle {
            color: Theme.raised
            border.color: Theme.lineStrong
            radius: 6
        }
    }
}
