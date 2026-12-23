import QtQuick
import QtQuick.Layouts

// Tiroir des réglages sur un téléphone : sous l'image, ou à droite en paysage (`sideways`).
// On le tire ou on le replie pour donner plus de place à l'image.
Rectangle {
    id: sheet
    property bool sideways: false
    property real available: 800
    property bool open: true
    property real part: 0.38
    readonly property bool step: Recipe.stepOf(Dev.node)?.can_skip ?? false
    readonly property real full: sideways ? Math.min(340, available * 0.42) : available * part

    implicitWidth: sideways ? (open ? full : 48) : 100
    implicitHeight: sideways ? 100 : open ? full : head.height
    color: Theme.panel
    clip: true

    Connections {
        target: Dev
        function onNodeChanged() {
            sheet.open = true
            scroll.contentY = 0
        }
    }
    Rectangle { width: sheet.sideways ? 1 : parent.width; height: sheet.sideways ? parent.height : 1; color: Theme.line; z: 2 }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Item {
            id: head
            Layout.fillWidth: true
            implicitHeight: 52

            Rectangle { // prise pour tirer
                visible: !sheet.sideways
                anchors { top: parent.top; topMargin: 5; horizontalCenter: parent.horizontalCenter }
                width: 38
                height: 4
                radius: 2
                color: Theme.lineStrong
            }
            DragHandler {
                enabled: !sheet.sideways
                target: null
                property real from
                onActiveChanged: if (active) from = sheet.open ? sheet.part : head.height / sheet.available
                onTranslationChanged: {
                    if (!active)
                        return
                    const next = from - translation.y / sheet.available
                    sheet.open = next > 0.16
                    if (sheet.open)
                        sheet.part = Math.min(0.62, next)
                }
            }
            RowLayout {
                anchors { fill: parent; leftMargin: sheet.open || !sheet.sideways ? 14 : 2; rightMargin: 4 }
                spacing: 2

                Txt {
                    visible: sheet.open || !sheet.sideways
                    text: Dev.title(Dev.node)
                    kind: Txt.H2
                    wrapMode: Text.NoWrap
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }
                IconBtn {
                    visible: sheet.open && !["photos", "styles"].includes(Dev.node)
                    glyph: "eye"
                    on: Dev.seen === Dev.node
                    text: Tr.t("develop.eye", { step: Dev.title(Dev.node) })
                    onClicked: Dev.look(Dev.node)
                }
                Toggle {
                    visible: sheet.open && sheet.step
                    text: Tr.t("develop.switch", { step: Dev.title(Dev.node) })
                    on: !Recipe.isOff(Dev.node)
                    onFlipped: Recipe.flip(Dev.node)
                }
                IconBtn {
                    glyph: sheet.sideways ? (sheet.open ? "right" : "left") : sheet.open ? "down" : "raise"
                    glyphSize: 18
                    text: Tr.first([sheet.open ? "sheet.close" : "sheet.open", "common.advanced"])
                    onClicked: sheet.open = !sheet.open
                }
            }
        }
        ScrollPage {
            id: scroll
            visible: sheet.open
            margin: 14
            Layout.fillWidth: true
            Layout.fillHeight: true
            StepPanel { Layout.fillWidth: true }
        }
    }
}
