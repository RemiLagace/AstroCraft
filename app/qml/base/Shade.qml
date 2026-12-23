pragma ComponentBehavior: Bound
import QtQuick

// Assombrit tout sauf `hole`.
Item {
    id: shade
    property rect hole
    anchors.fill: parent

    Repeater {
        model: [
            Qt.rect(0, 0, shade.width, shade.hole.y),
            Qt.rect(0, shade.hole.bottom, shade.width, shade.height - shade.hole.bottom),
            Qt.rect(0, shade.hole.y, shade.hole.x, shade.hole.height),
            Qt.rect(shade.hole.right, shade.hole.y, shade.width - shade.hole.right, shade.hole.height)
        ]
        Rectangle {
            required property rect modelData
            x: modelData.x
            y: modelData.y
            width: Math.max(0, modelData.width)
            height: Math.max(0, modelData.height)
            color: Theme.shade
        }
    }
}
