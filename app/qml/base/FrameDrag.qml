import QtQuick

// Glissement à la souris ou au doigt, mesuré en parts de `space`. L'image ne défile pas pendant ce temps.
MouseArea {
    id: area
    required property Item space
    property point start
    signal started(point at) // en parts de `space`
    signal dragged(real dx, real dy)
    signal ended()

    preventStealing: true
    hoverEnabled: false

    function at(mouse) {
        const p = area.mapToItem(space, mouse.x, mouse.y)
        return Qt.point(p.x / space.width, p.y / space.height)
    }
    onPressed: mouse => {
        start = at(mouse)
        started(start)
    }
    onPositionChanged: mouse => {
        const p = at(mouse)
        dragged(p.x - start.x, p.y - start.y)
    }
    onReleased: ended()
    onCanceled: ended()
}
