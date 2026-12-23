pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Un des trois temps : cible, mise au point, photos. Un seul est ouvert à la fois.
ColumnLayout {
    id: stage
    property string name
    property int number
    readonly property bool opened: Scope.stage === name
    readonly property string summary: name === "target" && Scope.target ? Scope.targetName(Scope.target)
        : name === "focus" && Scope.sizes.length ? Tr.t("focus.size", { n: Scope.sizes[Scope.sizes.length - 1] }) : ""

    spacing: 8

    AbstractButton {
        id: head
        text: Tr.t("stage." + stage.name)
        enabled: stage.name === "target" || Scope.target !== null
        implicitHeight: 44
        focusPolicy: Qt.StrongFocus
        Accessible.role: Accessible.Button
        Accessible.name: text
        Accessible.checked: stage.opened
        Layout.fillWidth: true
        onClicked: Scope.stage = stage.name

        contentItem: RowLayout {
            spacing: 12
            StepBadge {
                number: stage.number
                filled: stage.opened
                ink: head.enabled ? Theme.text : Theme.muted
            }
            Txt {
                text: head.text
                kind: Txt.H2
                color: head.enabled ? Theme.text : Theme.muted
                Layout.fillWidth: true
            }
            Txt {
                visible: !stage.opened && text !== ""
                text: stage.summary
                kind: Txt.Small
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                Layout.maximumWidth: head.width * 0.45
            }
        }
        background: Rectangle {
            radius: Theme.radius
            color: head.hovered && !stage.opened ? Theme.hover : "transparent"
            FocusRing { shown: head.visualFocus; gap: 0 }
        }
    }
    Loader {
        active: stage.opened
        visible: active
        Layout.fillWidth: true
        sourceComponent: stage.name === "target" ? target : stage.name === "focus" ? focusing : shoot
    }
    Rectangle { implicitHeight: 1; color: Theme.line; Layout.fillWidth: true }

    Component { id: target; TargetStage { } }
    Component { id: focusing; FocusStage { } }
    Component { id: shoot; ShootStage { } }
}
