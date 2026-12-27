import QtQuick
import "../logic/zones.js" as Zones

// Vrais pixels de l'image, dans le coin opposé à l'endroit regardé. On la fait glisser, et on y touche un objet à garder.
Rectangle {
    id: loupe
    property size room: Qt.size(1000, 700)
    property real above: 0 // place prise en haut par le message, dont le lien doit rester à portée
    readonly property real below: room.height - above - 6 - 58 // ce qui reste sous lui, au-dessus des outils
    readonly property bool standing: room.height > room.width * 0.9
    readonly property bool narrow: room.width < 600 // au téléphone, presque toute la largeur : un cercle doit y tenir à l'aise
    readonly property real wide: Math.round(Math.min(560, room.width * (narrow ? 0.82 : 0.45)))
    readonly property bool high: atTop || room.height < 420
    readonly property real best: Math.min(400, wide * (standing ? 0.9 : 0.7), room.height * (narrow ? 0.62 : 0.5))
    readonly property bool under: high && above > 0 && below >= best * 0.85 // sinon, elle y perdrait trop : elle le couvre
    readonly property real tall: Math.round(under ? Math.min(best, below) : best)
    // Un écran très fin montre plus de pixels de l'image dans la même place, sans les rapetisser jusqu'à l'illisible
    property real density: Math.min(Math.max(Screen.devicePixelRatio / 1.5, 1), 2)
    property point spot // endroit qui décide du coin : la loupe ne saute pas sous le doigt pendant un glissement
    readonly property bool atLeft: spot.x > 0.5
    readonly property bool atTop: standing && spot.y > 0.5
    readonly property bool keeps: Dev.mask && Dev.keeping

    x: atLeft ? 12 : room.width - width - 12
    y: high ? (under ? above + 6 : 12) : room.height - height - (atLeft || standing ? 68 : 12)
    width: wide + 2
    height: tall + 2
    radius: Theme.radius
    color: Theme.panel
    border.color: Theme.lineStrong

    function follow() {
        if (Dev.loupe && !slide.moving)
            spot = Qt.point(Dev.loupe.x, Dev.loupe.y)
    }
    Connections {
        target: Dev
        function onLoupeChanged() { loupe.follow() }
    }
    Component.onCompleted: follow()
    Binding { target: Dev; property: "loupeSize"; value: Qt.size(Math.round(loupe.wide * loupe.density), Math.round(loupe.tall * loupe.density)) }

    Rectangle {
        x: 1
        y: 1
        width: loupe.wide
        height: loupe.tall
        color: "#000000"
        clip: true

        Item {
            id: board
            readonly property var pane: Dev.pane ?? [0, 0, loupe.wide, loupe.tall]
            readonly property var got: Dev.paneShown ?? pane
            readonly property real scaling: Math.min(loupe.wide / pane[2], loupe.tall / pane[3])
            anchors.centerIn: parent
            width: pane[2] * scaling
            height: pane[3] * scaling

            Photo { // l'image reçue suit le doigt en attendant la suivante
                x: (board.got[0] - board.pane[0]) * board.scaling
                y: (board.got[1] - board.pane[1]) * board.scaling
                width: board.got[2] * board.scaling
                height: board.got[3] * board.scaling
                image: Dev.zoomed.image
                alt: Tr.t("develop.loupe.title")
                smooth: false
            }
            FrameDrag {
                id: slide
                property var from
                property bool moving: false
                anchors.fill: parent
                space: board
                cursorShape: moving ? Qt.ClosedHandCursor : loupe.keeps ? Qt.PointingHandCursor : Qt.OpenHandCursor
                onStarted: {
                    from = Dev.pane
                    moving = false
                }
                onDragged: (dx, dy) => {
                    if (!from || !moving && Math.hypot(dx * width, dy * height) < 10)
                        return
                    moving = true
                    Dev.slideLoupe(from, dx * from[2], dy * from[3])
                }
                onClicked: {
                    if (!moving && from && loupe.keeps)
                        Dev.keepAt(start.x, start.y, (Theme.compact ? 26 : 16) / width, zones.place, [width, height])
                }
                onEnded: Qt.callLater(() => moving = false)
            }
            ZonesOverlay {
                id: zones
                visible: (Dev.circling || Dev.keeping) && !Dev.comparing && Dev.pane !== null
                anchors.fill: parent
                place: Dev.place && Dev.pane ? Zones.within(Dev.place, Dev.size, Dev.pane) : null
                reach: Math.max(44, loupe.tall * 0.4) // un grand cercle laisse la loupe glisser autour de son centre
            }
        }
    }
    Rectangle { // posé sur l'image, pour lui laisser toute la place
        anchors { left: parent.left; bottom: parent.bottom; margins: 7 }
        width: label.width + 16
        height: label.height + 8
        radius: 6
        color: Theme.glass
        Txt {
            id: label
            anchors.centerIn: parent
            text: Tr.t(loupe.keeps ? "develop.loupe.keep" : "develop.loupe.title")
            font.pixelSize: 13
        }
    }
    IconBtn {
        anchors { right: parent.right; top: parent.top; margins: 5 }
        glyph: "close"
        text: Tr.t("common.close")
        fill: Theme.glass
        onClicked: Dev.loupe = null
    }
}
