import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Une image enregistrée. Balayée vers la gauche, elle découvre « Supprimer ». Sur un ordinateur, une corbeille est aussi à côté ;
// en format étroit, seulement pour un lecteur d'écran, qui ne sait pas balayer.
SwipeDelegate {
    id: row
    property var file
    property bool fresh: false // du dernier enregistrement
    property bool forever: !Device.hasTrash // effacée pour de bon : un seul toucher ne suffit pas
    signal download()
    signal remove()

    padding: 0
    clip: true
    implicitHeight: Math.max(line.implicitHeight, Theme.compact ? 56 : 48)
    focusPolicy: Qt.NoFocus // ses boutons le prennent
    hoverEnabled: false
    Accessible.ignored: true
    background: Rectangle { color: Theme.panel } // opaque : il cache « Supprimer »

    swipe.right: Button {
        id: red
        height: row.height
        anchors.right: parent.right
        text: Tr.t("share.delete")
        enabled: row.swipe.position < 0 // caché, il ne doit pas répondre
        focusPolicy: Qt.NoFocus
        Accessible.name: Tr.t("share.deletefile", { name: row.file.name })
        onClicked: {
            row.swipe.close()
            row.remove()
        }
        contentItem: Txt {
            text: red.text
            color: Theme.inkOnAccent
            font.weight: Font.DemiBold
            wrapMode: Text.NoWrap
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignVCenter
            leftPadding: 14
            rightPadding: 14
        }
        background: Rectangle { color: Theme.warn }
    }

    contentItem: RowLayout {
        id: line
        spacing: 4

        Rectangle { implicitWidth: 2; color: row.fresh ? Theme.accent : "transparent"; Layout.fillHeight: true }
        ColumnLayout {
            spacing: 1
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.topMargin: 5
            Layout.bottomMargin: 5
            Txt { text: row.file.name; font.pixelSize: 14; font.weight: Font.Medium; wrapMode: Text.NoWrap; elide: Text.ElideMiddle; Layout.fillWidth: true }
            Txt {
                text: [Tr.t("format." + row.file.kind), Tr.bytes(row.file.size), Tr.date(row.file.date)].join(" · ")
                kind: Txt.Small
                Layout.fillWidth: true
            }
        }
        IconBtn {
            visible: /\.(jpe?g|png)$/i.test(row.file.name)
            glyph: "open"
            text: Tr.t("share.openfile", { name: row.file.name })
            onClicked: Api.open(row.file.path)
        }
        IconBtn {
            glyph: "download"
            text: Tr.t("share.downloadfile", { name: row.file.name })
            onClicked: row.download()
        }
        IconBtn {
            visible: !Theme.compact || Device.reader
            glyph: "trash"
            text: Tr.t("share.deletefile", { name: row.file.name })
            onClicked: row.forever ? Ui.open(ask, { file: row.file }) : row.remove()
        }
    }
    Component { id: ask; DeleteFileDialog { onAccepted: row.remove() } }
}
