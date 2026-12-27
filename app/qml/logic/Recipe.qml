pragma Singleton
import QtQuick

// La recette en cours : modifications, annuler et rétablir, enregistrement différé.
QtObject {
    id: recipe

    property string projectId: ""
    property var value: ({ off: [], zones: [], keep: [], vivid: {}, optics: 50 })
    property var undone: []
    property var done: []
    readonly property bool canUndo: done.length > 0
    readonly property bool canRedo: undone.length > 0

    property string lastKey: ""
    property real lastTime: 0
    property bool unsaved: false
    property var saving: Promise.resolve()
    readonly property Timer timer: Timer {
        interval: 500
        onTriggered: recipe.flush()
    }

    function defaults() {
        const p = Store.project
        const out = { palette: p.palettes[0] || null, mix: null, base: null, vivid: {}, zones: [], keep: [], off: [], optics: 50 }
        for (const step of p.steps)
            for (const [name, limits] of Object.entries(step.params))
                if (limits)
                    out[name] = limits[2]
        return out
    }
    /// Reprend la recette du projet ouvert ; garde les réglages en cours si c'est déjà la bonne.
    /// Sans réglage en cours, on repart du projet : ses palettes changent quand ses photos arrivent.
    function load() {
        const p = Store.project
        const known = projectId === p.id && (canUndo || canRedo || unsaved)
        const next = Object.assign({}, known ? value : defaults(), known ? {} : p.recipe)
        const lost = !p.palettes.includes(next.palette) // les filtres ont changé
        if (lost)
            next.palette = p.palettes[0] || null
        if (known) {
            if (lost)
                value = next
            return
        }
        projectId = p.id
        done = []
        undone = []
        lastKey = ""
        value = next
    }

    /// `key` regroupe un même geste (glisser un curseur) en une seule annulation.
    /// Une clé « #… » désigne un geste unique : il reste groupé aussi longtemps qu'il dure.
    function edit(changes, key) {
        const now = Date.now()
        if (!key || key !== lastKey || (key[0] !== "#" && now - lastTime > 1200))
            done = done.concat([value]).slice(-200)
        undone = []
        lastKey = key ?? ""
        lastTime = now
        apply(Object.assign({}, value, changes))
    }
    function apply(next) {
        value = next
        unsaved = true
        timer.restart()
    }
    function undo() {
        if (!canUndo)
            return
        undone = undone.concat([value])
        lastKey = ""
        const back = done[done.length - 1]
        done = done.slice(0, -1)
        apply(back)
    }
    function redo() {
        if (!canRedo)
            return
        done = done.concat([value])
        lastKey = ""
        const next = undone[undone.length - 1]
        undone = undone.slice(0, -1)
        apply(next)
    }
    /// Enregistre tout de suite ce qui ne l'est pas encore.
    function flush() {
        timer.stop()
        saving = saving.then(() => {
            if (!unsaved)
                return undefined
            unsaved = false
            const id = projectId
            return Net.attempt(Net.patch(Store.path("", id), { recipe: value })).then(p => {
                if (p && Store.project?.id === id)
                    Store.setProject(p)
            })
        })
        return saving
    }

    // ----------------------------------------------------------- étapes

    function stepOf(id) { return Store.steps.find(s => s.id === id) }
    function isOff(id) { return value.off.includes(id) }
    function without(ids) { return value.off.filter(s => !ids.includes(s)) }
    function flip(id) { edit({ off: isOff(id) ? without([id]) : value.off.concat([id]) }) }
    /// Toucher un réglage d'une étape sautée la remet en marche.
    function change(name, v, key) {
        const step = Store.steps.find(s => name in s.params)
        const changes = {}
        changes[name] = v
        if (step && isOff(step.id))
            changes.off = without([step.id])
        edit(changes, key)
    }
    /// Un style règle plusieurs étapes d'un coup.
    function useStyle(name) {
        const values = Store.styles[name]
        const touched = Store.steps.filter(s => Object.keys(s.params).some(p => p in values)).map(s => s.id)
        edit(Object.assign({}, values, { off: without(touched) }))
    }
    function hasStyle(name) { return Object.entries(Store.styles[name]).every(e => value[e[0]] === e[1]) }
}
