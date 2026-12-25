pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

// Texte complet d'une licence, un paragraphe par ligne : seuls ceux à l'écran existent.
AppDialog {
    id: dialog
    required property var item

    wide: true
    title: item.name

    ListView {
        id: page
        objectName: "license"
        anchors.fill: parent
        implicitHeight: 720
        clip: true
        spacing: 12
        boundsBehavior: Flickable.StopAtBounds
        model: Licenses.full(dialog.item)
        ScrollBar.vertical: Scroller { }
        Wheel { view: page }
        header: Item {
            width: page.width
            height: address.text ? address.height + 12 : 0
            Txt {
                id: address
                x: 20
                width: parent.width - 40
                text: dialog.item.url
                kind: Txt.Small
                wrapMode: Text.WrapAnywhere
            }
        }
        delegate: Txt {
            required property string modelData
            width: ListView.view.width // une liste ignore `x`
            leftPadding: 20
            rightPadding: 20
            text: modelData
            kind: Txt.Muted
        }
    }
}
