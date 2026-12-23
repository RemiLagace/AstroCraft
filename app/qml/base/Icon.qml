import QtQuick
import "icons.js" as Icons

Glyph {
    property string name
    property real size: 20

    implicitWidth: size
    implicitHeight: size
    color: Theme.text
    stroke: Math.max(1.2, 1.6 * size / 22) * 24 / size
    path: Icons.path(name)
    Accessible.ignored: true
}
