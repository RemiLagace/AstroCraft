import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Une photo : toucher l'image l'agrandit, le bouton la garde ou la met de côté.
Rectangle {
    id: tile
    property string frameId
    readonly property var frame: Sorting.byId[frameId] ?? ({ name: "", problems: [], keep: true })
    // Les photos d'une série commencent pareil : un nom trop long perd son milieu, jamais sa fin
    readonly property string stem: frame.name.replace(/\.(fits?|fts)(\.fz|\.gz)?$/i, "")
    readonly property string reason: frame.problems.length ? frame.problems.map(p => Tr.label("problem", p)).join(" · ")
        : frame.keep ? "" : Tr.t("sort.byyou")
    signal enlarged()

    implicitHeight: column.implicitHeight
    radius: Theme.radius
    color: Theme.panel

    ColumnLayout {
        id: column
        width: parent.width
        spacing: 0

        AbstractButton {
            id: thumb
            text: Tr.t("sort.enlarge", { name: tile.frame.name })
            implicitHeight: tile.width * 2 / 3
            focusPolicy: Qt.StrongFocus
            Accessible.role: Accessible.Button
            Accessible.name: text
            Layout.fillWidth: true
            onClicked: tile.enlarged()

            contentItem: Rectangle {
                color: "#000000"
                topLeftRadius: Theme.radius
                topRightRadius: Theme.radius
                Photo {
                    anchors.fill: parent
                    cover: true
                    source: tile.frameId ? Sorting.picture(tile.frameId, 400) : ""
                    opacity: tile.frame.keep ? 1 : 0.38
                }
                Rectangle {
                    visible: tile.reason !== ""
                    anchors { left: parent.left; bottom: parent.bottom; margins: 6 }
                    width: Math.min(words.implicitWidth + 16, parent.width - 12)
                    height: words.height + 6
                    radius: 4
                    color: Theme.glass
                    Txt {
                        id: words
                        anchors.centerIn: parent
                        width: Math.min(implicitWidth, tile.width - 28)
                        text: tile.reason
                        kind: Txt.Small
                        color: Theme.text
                    }
                }
            }
            HoverHandler { cursorShape: Qt.PointingHandCursor }
            FocusRing { shown: thumb.visualFocus; gap: -2 }
        }
        RowLayout {
            spacing: 4
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 4

            Txt {
                text: tile.stem
                font.pixelSize: 12
                color: Theme.muted
                wrapMode: Text.NoWrap
                elide: Text.ElideMiddle
                Layout.fillWidth: true
            }
            KeepBtn {
                keep: tile.frame.keep
                onClicked: Sorting.flip(tile.frameId)
            }
        }
    }
}
