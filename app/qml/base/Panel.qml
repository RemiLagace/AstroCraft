import QtQuick
import QtQuick.Layouts

// Encadré à contenu vertical.
Rectangle {
    id: panel
    default property alias content: column.data
    property real pad: Theme.compact ? 14 : 20
    property alias spacing: column.spacing

    implicitWidth: column.implicitWidth + 2 * pad
    implicitHeight: column.implicitHeight + 2 * pad
    color: Theme.panel
    radius: Theme.radius

    ColumnLayout {
        id: column
        x: panel.pad
        y: panel.pad
        width: panel.width - 2 * panel.pad
        spacing: 12
    }
}
