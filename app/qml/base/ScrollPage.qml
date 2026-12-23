import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Page qui défile, à contenu vertical centré. Suit la commande choisie au clavier.
Flickable {
    id: page
    default property alias content: column.data
    property real maxWidth: 1060
    property real margin: Theme.gap
    property alias spacing: column.spacing

    contentWidth: width
    contentHeight: column.implicitHeight + 2 * margin
    boundsBehavior: Flickable.StopAtBounds
    clip: true
    ScrollBar.vertical: Scroller { }

    ColumnLayout {
        id: column
        width: Math.min(page.width - 2 * page.margin, page.maxWidth)
        x: (page.width - width) / 2
        y: page.margin
        spacing: 16
    }

    FocusFollower { view: page }
    Wheel { view: page }
}
