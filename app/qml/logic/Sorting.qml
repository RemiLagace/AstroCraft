pragma Singleton
import QtQuick

// Photos gardées ou non : la réponse est immédiate à l'écran, puis confirmée par le moteur.
QtObject {
    id: sorting
    property bool onlyAside: false
    readonly property var frames: Store.frames
    readonly property var byId: {
        const out = {}
        for (const f of frames ?? [])
            out[f.id] = f
        return out
    }
    readonly property var lights: (frames ?? []).filter(f => f.kind === "light")

    function setKeep(ids, keep) {
        if (keep !== null)
            Store.frames = frames.map(f => ids.includes(f.id) ? Object.assign({}, f, { keep: keep, manual: true }) : f)
        const id = Store.projectId
        return Net.attempt(Net.post(Store.path("/frames"), { ids: ids, keep: keep })).then(project => {
            if (project?.counts && Store.projectId === id)
                Store.setProject(project)
            if (keep === null || !project)
                return Net.attempt(Store.loadFrames())
            return undefined
        })
    }
    function flip(id) { return setKeep([id], !byId[id].keep) }
    function forget(filter) { return setKeep(lights.filter(f => f.filter === filter && f.manual).map(f => f.id), null) }
    function setPicky(value) {
        return Net.attempt(Store.patchProject({ picky: value })).then(() => Net.attempt(Store.loadFrames()))
    }
    function picture(id, width) { return Store.path("/frames/" + encodeURIComponent(id) + "/image?v=2&width=" + width) }

    /// Lignes de la grille : un titre par filtre, puis les photos, `across` par ligne.
    function rows(across) {
        const order = Store.filters.map(f => f.filter)
        const groups = {}
        for (const f of lights) {
            if (!onlyAside || !f.keep)
                (groups[f.filter] = groups[f.filter] || []).push(f.id)
        }
        const out = []
        for (const name of Object.keys(groups).sort((a, b) => order.indexOf(a) - order.indexOf(b))) {
            out.push({ filter: name, ids: [] })
            for (let i = 0; i < groups[name].length; i += across)
                out.push({ filter: "", ids: groups[name].slice(i, i + across) })
        }
        return out
    }
}
