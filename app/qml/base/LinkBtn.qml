import QtQuick
import QtQuick.Controls.Basic

// Action secondaire, écrite comme un lien.
AbstractButton {
    id: btn
    implicitHeight: Math.max(Theme.compact ? 44 : 28, contentItem.implicitHeight)
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.45
    Accessible.role: Accessible.Button
    Accessible.name: text

    contentItem: Text {
        text: btn.text
        textFormat: Text.PlainText
        color: btn.hovered ? Theme.accentHover : Theme.accent
        font.pixelSize: 14
        font.underline: true
        wrapMode: Text.Wrap
        verticalAlignment: Text.AlignVCenter
    }
    background: Item { FocusRing { shown: btn.visualFocus } }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
