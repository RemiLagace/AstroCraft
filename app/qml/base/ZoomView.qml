import QtQuick

// Image ajustée à la place offerte, qu'on agrandit à deux doigts ou à la molette et qu'on déplace.
// Les enfants se posent sur l'image et la suivent.
Item {
    id: view
    property alias photo: picture
    property alias source: picture.source
    property alias image: picture.image
    property alias alt: picture.alt
    property real inset: 0 // marge pour les poignées
    property real bottomInset: inset
    property bool tapZoom: true // deux touches agrandissent ; sinon `tapped` répond tout de suite
    property real zoom: 1
    readonly property Item board: sheet
    readonly property bool ready: picture.ready
    default property alias overlay: sheet.data
    signal tapped(real x, real y) // en parts de l'image

    readonly property size whole: picture.ready ? photo.naturalSize : Qt.size(3, 2)
    readonly property real fit: Math.max(0.001, Math.min((width - 2 * inset) / whole.width, (height - inset - bottomInset) / whole.height))

    clip: true

    function zoomTo(next, px, py) {
        next = Math.min(Math.max(next, 1), 12)
        const fx = (flick.contentX + px - sheet.x) / sheet.width
        const fy = (flick.contentY + py - sheet.y) / sheet.height
        zoom = next
        flick.contentX = Math.min(Math.max(0, sheet.x + fx * sheet.width - px), Math.max(0, flick.contentWidth - width))
        flick.contentY = Math.min(Math.max(0, sheet.y + fy * sheet.height - py), Math.max(0, flick.contentHeight - height))
    }

    Flickable {
        id: flick
        anchors.fill: parent
        contentWidth: Math.max(width, sheet.width + 2 * view.inset)
        contentHeight: Math.max(height, sheet.height + view.inset + view.bottomInset)
        interactive: view.zoom > 1
        boundsBehavior: Flickable.StopAtBounds

        Item {
            id: sheet
            width: view.whole.width * view.fit * view.zoom
            height: view.whole.height * view.fit * view.zoom
            x: Math.max(view.inset, (flick.width - width) / 2)
            y: Math.max(view.inset, view.inset + (flick.height - view.inset - view.bottomInset - height) / 2)

            Photo { id: picture; anchors.fill: parent }
            TapHandler {
                gesturePolicy: TapHandler.DragThreshold
                onSingleTapped: point => view.tapped(point.position.x / sheet.width, point.position.y / sheet.height)
                onDoubleTapped: point => {
                    if (!view.tapZoom)
                        return
                    const at = sheet.mapToItem(view, point.position)
                    view.zoomTo(view.zoom > 1 ? 1 : 3, at.x, at.y)
                }
            }
        }
    }
    PinchHandler {
        target: null
        onScaleChanged: delta => view.zoomTo(view.zoom * delta, centroid.position.x, centroid.position.y)
    }
    WheelHandler {
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
        onWheel: event => view.zoomTo(view.zoom * Math.pow(1.0015, event.angleDelta.y), event.x, event.y)
    }
}
