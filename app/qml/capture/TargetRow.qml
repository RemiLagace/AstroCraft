import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

AbstractButton {
    id: row
    required property var modelData
    readonly property bool on: Scope.target?.id === modelData.id

    text: Scope.targetName(modelData)
    implicitHeight: line.implicitHeight + 16
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.RadioButton
    Accessible.name: text
    Accessible.description: [kindText.text, sky.text, best.text].join(", ")
    Accessible.checked: on
    onClicked: Scope.choose(modelData)

    contentItem: Item {
        RowLayout {
            id: line
            anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 10 }
            spacing: 12

            ColumnLayout {
                spacing: 1
                Layout.fillWidth: true
                Txt { text: row.text; kind: Txt.Strong; Layout.fillWidth: true }
                Txt {
                    id: kindText
                    text: Tr.label("kind", row.modelData.kind) + " · " + Tr.t("difficulty." + row.modelData.difficulty)
                    kind: Txt.Small
                    Layout.fillWidth: true
                }
            }
            ColumnLayout {
                spacing: 1
                Layout.maximumWidth: row.width * 0.5
                Txt {
                    id: sky
                    visible: text !== ""
                    text: row.modelData.altitude == null ? "" : row.modelData.altitude > 0
                        ? Tr.t("target.altitude", { alt: Tr.num(row.modelData.altitude) }) : Tr.t("target.below")
                    font.pixelSize: 14
                    Layout.alignment: Qt.AlignRight
                }
                Txt {
                    id: best
                    visible: text !== ""
                    text: row.modelData.best ? Tr.t("target.best", { time: row.modelData.best, alt: Tr.num(row.modelData.best_altitude) }) : ""
                    kind: Txt.Small
                    horizontalAlignment: Text.AlignRight
                    Layout.alignment: Qt.AlignRight
                }
            }
        }
    }
    background: Rectangle {
        radius: Theme.radius
        color: row.on ? Theme.accentSoft : row.hovered || row.down ? Theme.hover : "transparent"
        border.color: row.on ? Theme.accent : "transparent"
        FocusRing { shown: row.visualFocus; gap: -1 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
