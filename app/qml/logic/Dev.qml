pragma Singleton
import QtQuick
import "crop.js" as Frame
import "zones.js" as Zones

// Écran Embellir : étape choisie, aperçu, loupe, comparaison et vignettes.
QtObject {
    id: dev

    readonly property var heavy: ["photos", "stack", "optics", "starless"]
    readonly property var chain: heavy.concat(Store.steps.map(s => s.id))

    property string projectId: ""
    property bool active: false // l'écran est affiché
    property string node: "light"
    property string view: "" // étape dont on regarde le résultat ; vide : image finale
    property bool glow: false // regarder la lueur enlevée plutôt que l'image
    property bool mask: false // regarder le masque des étoiles plutôt que l'image
    property bool burnt: false // regarder les zones toutes blanches plutôt que l'image
    property string burntStep: "" // étape qui les a blanchies, d'après le moteur ; vide : aucune
    property string burntBy: "" // réglage à changer : `core` à monter, un autre à baisser
    property var histogram: null // pixels du noir au blanc, sans les étoiles
    property var auto_: null // fond « auto » : doute, puis cercle à proposer ; gardé pour « sur mesure »
    property var states: ({})
    property int ms: -1
    property var loupe: null // {x, y}, en parts de l'image
    property size loupeSize: Qt.size(460, 320)
    property bool comparing: false
    property bool beforeReady: false
    property var error: null
    property var place: null // correspondance aperçu → image d'origine
    property var size: null // taille réelle de l'image finale
    property var thumbs: ({})
    property string thumbKey: ""
    property bool thumbBusy: false
    property string firstPhoto: ""
    property var paletteImages: ({})
    property string paletteKey: ""

    readonly property bool cropping: node === "crop"
    // La lueur se regarde depuis l'étape « Fond du ciel », si celle-ci enlève quelque chose
    readonly property bool hasGlow: node === "gradient" && Recipe.value.gradient > 0 && !Recipe.isOff("gradient")
    readonly property string seen: glow && hasGlow ? "glow" : mask && node === "starless" ? "mask" : burnt && canBurn ? "burnt" : view
    readonly property bool canBurn: ["light", "detail", "tone"].includes(node)
    readonly property int customSky: 4
    readonly property int autoSky: 5
    readonly property bool doubtful: hasGlow && Recipe.value.gradient === autoSky && auto_ !== null && auto_[0] !== 0
    readonly property bool circling: node === "gradient" && Recipe.value.gradient === customSky && !Recipe.isOff("gradient")
    readonly property bool keeping: node === "starless"
    // Cercles de l'étape choisie : objets protégés du fond du ciel, ou gardés au retrait des étoiles
    readonly property string circleList: keeping ? "keep" : "zones"
    readonly property var circles: Recipe.value[circleList] ?? []

    readonly property LatestImage preview: LatestImage {
        onDone: (headers, last) => dev.received(headers, last)
        onSame: {
            dev.ms = 0 // déplacer le cadre ne demande rien au moteur
            dev.states = {}
            dev.error = null
        }
        onFailed: (status, text) => dev.error = Net.failure(status, text)
    }
    // Ce que la loupe doit montrer, en pixels de l'image finale, et ce que montre l'image déjà reçue
    readonly property var pane: loupe && size ? Zones.pane(size, loupe.x, loupe.y, loupeSize.width, loupeSize.height) : null
    readonly property var paneShown: {
        const b = size && zoomed.body ? JSON.parse(zoomed.body) : null
        return b ? Zones.pane(size, b.x, b.y, b.width, b.height) : null
    }
    readonly property LatestImage zoomed: LatestImage {
        onFailed: (status, text) => dev.error = Net.failure(status, text)
    }
    readonly property LatestImage before: LatestImage {
        onDone: dev.beforeReady = true
        onSame: dev.beforeReady = true
        onFailed: (status, text) => dev.error = Net.failure(status, text)
    }
    readonly property Timer thumbTimer: Timer {
        interval: 600
        onTriggered: dev.loadThumbs()
    }
    readonly property Connections changes: Connections {
        target: Recipe
        function onValueChanged() {
            if (!dev.active)
                return
            dev.refresh()
            dev.thumbTimer.restart()
        }
    }

    function enter(compact) {
        if (projectId !== Store.projectId) {
            projectId = Store.projectId
            node = compact ? "styles" : "light"
            view = ""
            glow = false
            mask = false
            burnt = false
            burntStep = ""
            burntBy = ""
            histogram = null
            auto_ = null
            states = {}
            ms = -1
            loupe = null
            thumbs = {}
            thumbKey = ""
            firstPhoto = ""
            paletteImages = {}
            paletteKey = ""
            preview.clear()
            zoomed.clear()
            before.clear()
        }
        active = true
        renew()
    }
    /// Les piles ont pu changer : tout redemander.
    function renew() {
        preview.forget()
        before.forget()
        zoomed.forget()
        refresh()
        loadThumbs()
        Store.framesOnce().then(frames => {
            const first = (frames ?? []).find(f => f.kind === "light" && f.keep)
            firstPhoto = first ? Sorting.picture(first.id, 400) : ""
        }).catch(() => {})
    }
    function title(id) { return Tr.t(id === "styles" ? "develop.styles" : "node." + id) }
    function select(id) {
        const was = [cropping, seen].join()
        node = id
        if (id !== "gradient")
            glow = false
        if (id !== "starless")
            mask = false
        if (!canBurn)
            burnt = false
        if (was !== [cropping, seen].join())
            refresh()
    }
    function look(step) {
        view = seen === step ? "" : step
        glow = false
        mask = false
        burnt = false
        refresh()
    }
    function lookGlow(on) {
        glow = on
        refresh()
    }
    function lookMask(on) {
        mask = on
        refresh()
    }
    function lookBurnt(on) {
        burnt = on
        refresh()
    }

    // ----------------------------------------------------------- aperçu

    /// Pendant le recadrage, l'image arrive entière : le cadre est dessiné par-dessus.
    function asked(recipe) {
        const body = { recipe: cropping ? Object.assign({}, recipe, Frame.ZERO) : recipe }
        if (seen)
            body.view = seen
        return JSON.stringify(body)
    }
    function refresh() { preview.ask(Store.path("/preview"), asked(Recipe.value)) }
    function numbers(text, count) {
        const all = String(text ?? "").split(/[\s,]+/).filter(Boolean).map(Number)
        return all.length === count && all.every(isFinite) ? all : null
    }
    function received(headers, last) {
        const computed = String(headers["x-computed"] ?? "").split(",").map(s => s.trim())
        ms = Number(headers["x-ms"]) || 0
        size = numbers(headers["x-size"], 2)
        place = numbers(headers["x-place"], 7)
        auto_ = numbers(headers["x-auto"], 4) ?? auto_
        histogram = numbers(headers["x-histogram"], 64) ?? histogram
        const next = {}
        for (const s of Store.steps)
            next[s.id] = computed.includes(s.id) ? "fresh" : "reused"
        states = next
        error = null
        if (loupe && !cropping && last)
            loadLoupe()
    }
    function openLoupe(x, y) {
        if (cropping || comparing)
            return
        loupe = { x: Math.min(Math.max(x, 0), 1), y: Math.min(Math.max(y, 0), 1) }
        if (!preview.busy) // sinon l'aperçu en cours la demandera à la fin
            loadLoupe()
    }
    /// Fait glisser l'image sous la loupe, à partir de `from` (une valeur de `pane`), sans dépasser ses bords.
    function slideLoupe(from, dx, dy) {
        const middle = (start, part, all) => (Math.min(Math.max(start, 0), all - part) + part / 2) / all
        openLoupe(middle(from[0] - dx, from[2], size[0]), middle(from[1] - dy, from[3], size[1]))
    }
    function loadLoupe() {
        const body = { recipe: Recipe.value, x: loupe.x, y: loupe.y, width: loupeSize.width, height: loupeSize.height }
        if (seen)
            body.view = seen
        zoomed.ask(Store.path("/loupe"), JSON.stringify(body))
    }
    /// « Avant » : même cadrage et mêmes couleurs, mais toutes les étapes facultatives sautées.
    function compare(on) {
        if (comparing === on)
            return
        comparing = on
        if (!on) {
            beforeReady = false
            return
        }
        const same = {}
        for (const k of ["palette", "mix", "base", "optics", "keep"].concat(Object.keys(Recipe.stepOf("crop").params)))
            same[k] = Recipe.value[k]
        const recipe = Object.assign(Recipe.defaults(), same, { off: Store.steps.filter(s => s.can_skip).map(s => s.id) })
        before.ask(Store.path("/preview"), JSON.stringify({ recipe: cropping ? Object.assign(recipe, Frame.ZERO) : recipe }))
    }

    // ----------------------------------------------------------- vignettes

    function thumbsWanted() { return JSON.stringify([Store.projectId, Store.built, Recipe.value]) }
    function loadThumbs() {
        const key = thumbsWanted()
        if (!active || thumbBusy || key === thumbKey)
            return
        thumbBusy = true
        const finish = found => {
            thumbBusy = false
            if (key !== thumbsWanted()) { // la réponse est déjà périmée
                thumbTimer.restart()
                return
            }
            if (!found)
                return
            thumbKey = key
            const next = {}
            for (const x of found)
                next[x.id] = x.image
            thumbs = next
            const wrong = found.find(x => x.burnt)
            burntBy = wrong?.burnt ?? ""
            burntStep = wrong?.id ?? ""
        }
        // Les vignettes sont un confort : l'aperçu signale déjà les pannes
        Net.post(Store.path("/steps"), { recipe: Recipe.value, width: 160 }).then(finish, () => finish(null))
    }
    function thumb(id) { return id === "photos" ? firstPhoto : thumbs[id] ?? "" }

    /// Images des palettes, calculées une seule fois par pile.
    function loadPalettes() {
        const key = JSON.stringify([Store.projectId, Store.built])
        if (paletteKey === key)
            return
        paletteKey = key
        Recipe.flush().then(() => Net.attempt(Net.get(Store.path("/palettes?width=220")))).then(found => {
            if (!found) {
                paletteKey = ""
                return
            }
            const next = {}
            for (const x of found)
                next[x.id] = x.image
            paletteImages = next
        })
    }

    // ----------------------------------------------------------- état d'une étape

    function stateOf(id) {
        const filters = Store.heavyFilters
        if (id === "photos" || id === "styles")
            return "reused"
        if (heavy.includes(id))
            return filters.length && filters.every(f => f[id]) ? "reused" : "todo"
        return Recipe.isOff(id) ? "off" : states[id] ?? "reused"
    }
    function valueOf(id) {
        const r = Recipe.value, p = Store.project
        if (!p)
            return ""
        if (stateOf(id) === "off")
            return Tr.t("value.off")
        switch (id) {
        case "styles": {
            const mine = Object.keys(Store.styles).find(s => Recipe.hasStyle(s))
            return mine ? Tr.t("style." + mine) : ""
        }
        case "photos": return Tr.tn("count.photos", p.counts.kept)
        case "stack": return Tr.duration(p.filters.reduce((s, f) => s + (f.exposure || 0), 0))
        case "optics": return Tr.optics(r.optics)
        case "starless": return Tr.tn("count.filters", p.heavy.filters.length || p.built.length)
        case "crop": return r.angle ? Tr.minus(Tr.num(r.angle, 1)) + "°" : Tr.t(Frame.isCropped(r) ? "value.cropped" : r.autocrop ? "value.auto" : "value.full")
        case "gradient": return Tr.t(r.gradient === customSky ? "value.circles" : "gradient." + r.gradient)
        case "palette": return Tr.label("palette.short", r.palette)
        case "light": return Tr.num(r.brightness)
        case "colour": return Tr.num(r.saturation)
        case "tone": return Tr.num(r.contrast)
        }
        return Tr.num(r[id] ?? 0)
    }
    function later(id) { return seen !== "" && chain.indexOf(id) > chain.indexOf({ glow: "gradient", mask: "starless", burnt: "stars" }[seen] ?? seen) }

    // ----------------------------------------------------------- cercles

    function setCircles(next, key) { Recipe.edit({ [circleList]: next }, key) }
    function addZone() { setCircles(circles.concat([Zones.fresh(place)])) }
    function removeZone(i) { setCircles(circles.filter((_, n) => n !== i)) }
    function setZone(i, zone, key) { setCircles(circles.map((z, n) => n === i ? zone : z), key) }
    /// Garde l'objet touché, parti à tort avec les étoiles.
    function keepAt(x, y, radius, m = place, shown = size) {
        if (m && circles.length < Zones.MAX && !circles.some(z => Zones.holds(m, shown, z, x, y)))
            setCircles(circles.concat([Zones.touched(m, x, y, radius)]))
    }
    function setGradient(level) {
        // « Sur mesure » commence avec un cercle, sur l'objet si « auto » l'a trouvé, sinon au milieu
        if (level === customSky && !Recipe.value.zones.length)
            Recipe.edit({ gradient: level, zones: [auto_ ? auto_.slice(1) : Zones.fresh(place)], off: Recipe.without(["gradient"]) })
        else
            Recipe.change("gradient", level)
    }
}
