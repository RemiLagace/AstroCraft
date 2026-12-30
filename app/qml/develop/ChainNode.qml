import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Une étape : vignette, nom, valeur ; sur un ordinateur, aussi l'œil et l'interrupteur.
AbstractButton {
    id: card
    property string node
    property bool slim: false // téléphone
    property bool flat: false // téléphone couché : le nom sur la vignette
    readonly property bool on: Dev.node === node
    readonly property string state_: Dev.stateOf(node)
    readonly property string value: Dev.valueOf(node)
    readonly property bool burnt: Dev.burntStep !== "" && Dev.burntStep === node
    readonly property bool heavy: Dev.heavy.includes(node)

    text: Dev.title(node)
    opacity: Dev.later(node) ? 0.4 : 1
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: [text, value, node === "styles" ? "" : Tr.t("state." + state_), burnt ? Tr.t("develop.burnt.short") : ""].filter(Boolean).join(", ")
    Accessible.checked: on
    onClicked: Dev.select(node)

    contentItem: Item {
        ColumnLayout {
            anchors { fill: parent; margins: 1 }
            spacing: 3
            opacity: card.state_ === "off" ? 0.5 : 1

            Rectangle {
                color: card.node === "styles" ? Theme.accentSoft : "#000000"
                Layout.topMargin: 1
                Layout.leftMargin: 1
                Layout.rightMargin: 1
                Layout.fillWidth: true
                Layout.fillHeight: true
                Photo { anchors.fill: parent; cover: true; source: Dev.thumb(card.node) }
                Icon { visible: card.node === "styles"; anchors.centerIn: parent; name: "sliders"; color: Theme.accent; size: 22 }
            }
            Txt {
                text: card.text
                font.pixelSize: 12
                font.weight: Font.DemiBold
                lineHeight: 1
                maximumLineCount: card.slim ? 1 : 2
                elide: Text.ElideRight
                wrapMode: card.slim ? Text.NoWrap : Text.Wrap
                Layout.fillWidth: true
                Layout.leftMargin: 6
                Layout.rightMargin: 4
                Layout.bottomMargin: card.flat ? 4 : 0
            }
            Txt {
                visible: !card.flat
                text: card.value
                font.pixelSize: 12
                color: Theme.muted
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                Layout.fillWidth: true
                Layout.leftMargin: 6
                Layout.rightMargin: toggle.visible ? 38 : 4
                Layout.bottomMargin: 5
            }
        }
        Rectangle { // état : recalculée, réutilisée, à mettre à jour
            visible: card.node !== "styles"
            x: 6
            y: 6
            width: 10
            height: 10
            radius: 5
            color: card.state_ === "fresh" ? Theme.accent : "#000000"
            border { width: 2; color: card.state_ === "fresh" || card.state_ === "todo" ? Theme.accent : Theme.muted }
        }
    }
    AlertMark { // une partie de l'objet est toute blanche
        objectName: "alert"
        z: 1
        visible: card.burnt
        x: 22
        y: 4
    }
    background: Rectangle {
        radius: 5
        color: card.hovered || card.down ? Theme.hover : card.heavy ? Theme.bg : Theme.raised
        border {
            width: card.on ? 2 : 1
            color: card.on ? Theme.text : card.burnt ? Theme.alert : card.state_ === "fresh" || card.state_ === "todo" ? Theme.accent : Theme.line
        }
        FocusRing { shown: card.visualFocus; gap: 2 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }

    IconBtn {
        z: 1 // au-dessus de contentItem
        visible: !card.slim && card.node !== "photos"
        anchors { top: parent.top; right: parent.right; margins: 3 }
        size: 26
        glyphSize: 16
        glyph: "eye"
        fill: Theme.glass
        on: Dev.seen === card.node
        text: Tr.t("develop.eye", { step: card.text })
        onClicked: Dev.look(card.node)
    }
    Toggle {
        id: toggle
        z: 1
        visible: !card.slim && (Recipe.stepOf(card.node)?.can_skip ?? false)
        anchors { bottom: parent.bottom; right: parent.right; margins: 2 }
        tiny: true
        on: card.state_ !== "off"
        text: Tr.t("develop.switch", { step: card.text })
        onFlipped: Recipe.flip(card.node)
    }
}
