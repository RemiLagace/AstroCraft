pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Licence d'AstroCraft, puis chaque logiciel qu'il contient. Un clic ouvre le texte complet.
AppDialog {
    id: dialog
    readonly property var all: Licenses.list()

    wide: true
    title: Tr.t("licenses.title")

    ListView {
        id: list
        objectName: "licenses"
        anchors.fill: parent
        implicitHeight: 720
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        keyNavigationEnabled: true
        model: dialog.all.slice(1)
        ScrollBar.vertical: Scroller { }
        Wheel { view: list; least: 1 }

        header: ColumnLayout {
            width: list.width
            spacing: 10
            onHeightChanged: Qt.callLater(list.positionViewAtBeginning) // connue après coup : la liste s'ouvrirait trop bas

            Txt {
                text: Tr.t("licenses.free")
                Layout.fillWidth: true
                Layout.leftMargin: 20
                Layout.rightMargin: 20
            }
            Flow {
                spacing: 20
                Layout.fillWidth: true
                Layout.leftMargin: 20
                Layout.rightMargin: 20
                LinkBtn { text: dialog.all[0].license; onClicked: Ui.open(reader, { item: dialog.all[0] }) }
                LinkBtn { text: Tr.t("licenses.source"); onClicked: Qt.openUrlExternally(dialog.all[0].url) }
            }
            Txt {
                text: Tr.t("licenses.others")
                kind: Txt.Muted
                Layout.fillWidth: true
                Layout.leftMargin: 20
                Layout.rightMargin: 20
                Layout.topMargin: 8
                Layout.bottomMargin: 8
            }
        }
        delegate: AbstractButton {
            id: row
            required property var modelData
            width: ListView.view.width
            implicitHeight: Math.max(48, words.implicitHeight + 14)
            text: modelData.name
            focusPolicy: Qt.StrongFocus
            Accessible.role: Accessible.Button
            Accessible.name: text + ", " + modelData.license
            onClicked: Ui.open(reader, { item: modelData })

            contentItem: Item {
                ColumnLayout {
                    id: words
                    anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 20; rightMargin: 20 }
                    spacing: 0
                    Txt { text: row.text; kind: Txt.Strong; Layout.fillWidth: true }
                    Txt {
                        text: row.modelData.version ? row.modelData.version + " · " + row.modelData.license : row.modelData.license
                        kind: Txt.Small
                        Layout.fillWidth: true
                    }
                }
            }
            background: Rectangle {
                color: row.hovered || row.down ? Theme.raised : "transparent"
                Rectangle { width: parent.width; height: 1; anchors.bottom: parent.bottom; color: Theme.line }
                FocusRing { shown: row.visualFocus; gap: -2 }
            }
            HoverHandler { cursorShape: Qt.PointingHandCursor }
        }
    }
    Component { id: reader; LicenseText { } }
}
