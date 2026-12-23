pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

ColumnLayout {
    id: recent
    property var projects: null
    spacing: 8

    Txt { text: Tr.t("home.recent"); kind: Txt.H2; Layout.fillWidth: true }
    Txt {
        visible: recent.projects?.length === 0
        text: Tr.t("home.recent.none")
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    ColumnLayout {
        spacing: 0
        Layout.fillWidth: true

        Repeater {
            model: (recent.projects ?? []).slice(0, 30)

            AbstractButton {
                id: row
                required property var modelData
                readonly property string state_: modelData.stacked ? Tr.t("home.stacked") : Tr.t("home.notstacked")

                text: modelData.name
                Layout.fillWidth: true
                implicitHeight: 48
                focusPolicy: Qt.StrongFocus
                Accessible.role: Accessible.Button
                Accessible.name: text + ", " + state_
                onClicked: Store.go(modelData.stacked ? "develop" : "sort", modelData.id)

                contentItem: RowLayout {
                    spacing: 14
                    Txt {
                        text: row.text
                        kind: Txt.Strong
                        wrapMode: Text.NoWrap
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                        Layout.leftMargin: 8
                    }
                    Txt {
                        visible: Theme.width >= 480
                        text: Tr.date(row.modelData.created, false)
                        kind: Txt.Small
                        wrapMode: Text.NoWrap
                    }
                    Txt {
                        text: row.state_
                        kind: Txt.Small
                        color: Theme.text
                        wrapMode: Text.NoWrap
                        horizontalAlignment: Text.AlignRight
                        Layout.minimumWidth: 116
                        Layout.rightMargin: 8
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
    }
}
