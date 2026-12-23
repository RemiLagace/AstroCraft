import QtQuick
import QtQuick.Layouts

// Molette de souris : un cran amène l'élément suivant en haut (un dossier, une rangée de tuiles, un
// panneau), en douceur. Le pavé tactile et le doigt gardent leur défilement habituel.
WheelHandler {
    id: wheel
    required property Flickable view
    property real least: 60 // un titre ou une ligne de texte, plus petits, ne comptent pas pour un cran
    readonly property real low: view.originY
    readonly property real high: low + Math.max(0, view.contentHeight - view.height)
    readonly property NumberAnimation glide: NumberAnimation {
        target: wheel.view
        property: "contentY"
        duration: 180
        easing.type: Easing.OutCubic
    }
    readonly property Connections stop: Connections {
        target: wheel.view
        function onDraggingChanged() { if (wheel.view.dragging) wheel.glide.stop() }
    }
    property real turned: 0 // fraction de cran déjà tournée : 120 = un cran
    property int way: 0

    /// Haut de chaque élément, dans l'ordre. Une colonne ou une grille compte pour ses éléments.
    function tops() {
        const found = new Set()
        const visit = item => {
            for (const child of item.children) {
                if (!child.visible || child.height < 1 || child.width < 1)
                    continue
                const several = child instanceof GridLayout || child instanceof Loader
                    || child instanceof ColumnLayout && child.height > 160 || child.height > view.height * 0.75
                if (several && child.children.length)
                    visit(child)
                else
                    found.add(Math.round(child.mapToItem(view.contentItem, 0, 0).y))
            }
        }
        visit(view.contentItem)
        return Array.from(found).sort((a, b) => a - b)
    }
    /// Position suivante à partir de `from`, vers le bas (1) ou vers le haut (-1).
    function next(from, way, all) {
        const lead = all.length ? all[0] - low : 0 // la marge du premier élément est gardée pour les autres
        const places = all.map(y => y - (view instanceof ListView ? 0 : lead))
        const far = places.filter(y => (y - from) * way >= Math.max(1, least))
        const most = view.height * 0.75 // une très grande image se parcourt en plusieurs crans
        const to = far.length ? far[way > 0 ? 0 : far.length - 1] : from + way * most
        return Math.max(low, Math.min(high, Math.abs(to - from) > most ? from + way * most : to))
    }

    enabled: high > low
    target: null
    acceptedDevices: PointerDevice.Mouse // voir aussi src/truewheel.h
    onWheel: event => {
        const delta = -event.angleDelta.y
        if (!delta)
            return
        // Une souris précise envoie un cran en plusieurs morceaux, dont la somme vaut toujours 120
        if (Math.sign(delta) !== way)
            turned = 0
        way = Math.sign(delta)
        turned += delta
        const clicks = Math.floor((Math.abs(turned) + 60) / 120)
        if (turned * way < 60)
            return
        turned -= way * clicks * 120

        const all = tops()
        let to = glide.running ? glide.to : view.contentY // des crans rapprochés s'ajoutent
        for (let i = 0; i < clicks; i++)
            to = next(to, way, all)
        view.cancelFlick()
        glide.stop()
        glide.from = view.contentY
        glide.to = to
        glide.start()
    }
}
