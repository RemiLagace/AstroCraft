import QtQuick
import QtQuick.Layouts

// Vrais pixels de l'image, dans le coin opposé à l'endroit regardé.
Rectangle {
    id: loupe
    property size room: Qt.size(1000, 700)
    readonly property bool standing: room.height > room.width * 0.9
    readonly property real wide: Math.round(Math.min(460, room.width * (standing ? 0.62 : 0.45)))
    readonly property real tall: Math.round(Math.min(320, wide * 0.7, room.height * 0.5))
    readonly property bool atLeft: (Dev.loupe?.x ?? 0) > 0.5
    readonly property bool atTop: standing && (Dev.loupe?.y ?? 0) > 0.5

    x: atLeft ? 12 : room.width - width - 12
    y: atTop || room.height < 420 ? 12 : room.height - height - (atLeft || standing ? 68 : 12)
    width: wide + 2
    height: tall + foot.height + 2
    radius: Theme.radius
    color: Theme.panel
    border.color: Theme.lineStrong

    Binding { target: Dev; property: "loupeSize"; value: Qt.size(loupe.wide, loupe.tall) }

    Rectangle {
        x: 1
        y: 1
        width: loupe.wide
        height: loupe.tall
        color: "#000000"
        Photo {
            anchors.fill: parent
            image: Dev.zoomed.image
            alt: Tr.t("develop.loupe.title")
            smooth: false
        }
    }
    RowLayout {
        id: foot
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 14; rightMargin: 4 }
        Txt { text: Tr.t("develop.loupe.title"); font.pixelSize: 14; Layout.fillWidth: true }
        IconBtn { glyph: "close"; text: Tr.t("common.close"); onClicked: Dev.loupe = null }
    }
}
