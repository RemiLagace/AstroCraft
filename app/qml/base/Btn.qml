import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Bouton. `kind` : normal, primary, accent (contour), warn, plain (sans contour, sur une image).
Button {
    id: btn
    property string kind: "normal"
    property string glyph
    property string glyphAfter
    property bool small: false
    property bool on: false // enfoncé et tenu
    property string tip

    readonly property bool strong: kind === "primary" && enabled // éteint, un bouton plein serait illisible la nuit
    readonly property color ink: strong ? Theme.inkOnAccent : kind === "accent" ? Theme.accent : kind === "warn" ? Theme.warn : Theme.text

    implicitHeight: Math.max(small ? (Theme.compact ? 44 : 34) : 44, contentItem.implicitHeight + 12)
    leftPadding: small ? 12 : kind === "primary" ? 22 : 16
    rightPadding: leftPadding
    topPadding: 4
    bottomPadding: 4
    opacity: enabled ? 1 : kind === "primary" ? 0.8 : 0.45
    font.pixelSize: small ? 14 : 15
    font.weight: kind === "primary" ? Font.DemiBold : Font.Medium
    focusPolicy: Qt.StrongFocus
    Accessible.name: text !== "" ? text : tip
    Accessible.description: tip !== text ? tip : ""

    contentItem: Item {
        implicitWidth: row.implicitWidth
        implicitHeight: row.implicitHeight

        RowLayout {
            id: row
            anchors.centerIn: parent
            width: Math.min(implicitWidth, parent.width)
            spacing: 8

            Icon {
                visible: btn.glyph !== ""
                name: btn.glyph
                size: btn.small ? 17 : 20
                color: btn.ink
            }
            Text {
                visible: btn.text !== ""
                text: btn.text
                textFormat: Text.PlainText
                font: btn.font
                color: btn.ink
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
                Layout.fillWidth: true
            }
            Icon {
                visible: btn.glyphAfter !== ""
                name: btn.glyphAfter
                size: 18
                color: btn.ink
            }
        }
    }
    background: Rectangle {
        radius: Theme.radius
        color: btn.strong ? (btn.hovered || btn.down ? Theme.accentHover : Theme.accent)
             : btn.on ? Theme.accentSoft : btn.hovered && btn.enabled || btn.down ? Theme.hover : "transparent"
        border.width: btn.kind === "plain" && !btn.on ? 0 : 1
        border.color: btn.strong || btn.on || btn.kind === "accent" ? Theme.accent : btn.kind === "warn" ? Theme.warn : Theme.lineStrong

        FocusRing { shown: btn.visualFocus }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip { text: btn.tip; shown: btn.hovered && btn.tip !== btn.text }
}
