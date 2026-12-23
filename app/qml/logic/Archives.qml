pragma Singleton
import QtQuick

// Recherche dans les archives publiques, gardée d'un écran à l'autre.
QtObject {
    property var info: null // sources et cibles suggérées
    property string query: ""
    property var results: ({}) // source → {sets} ou {error}
    property int round: 0
    // Un nom inconnu l'est pour toutes les sources : une seule explication suffit
    readonly property var unknown: Object.values(results).map(r => r.error).find(e => e?.code === "archive_not_found") ?? null

    function load() {
        if (!info)
            Net.attempt(Net.get("archives/sources")).then(found => info = found ?? null)
    }
    function start(text) {
        const wanted = text.trim()
        if (!wanted || !info)
            return
        round++
        query = wanted
        results = {}
        info.sources.forEach(s => ask(s.id))
    }
    /// Chaque source répond à son rythme : ses résultats s'affichent dès qu'ils arrivent.
    function ask(source) {
        const mine = round
        set(source, undefined)
        Net.get("archives/search?q=" + encodeURIComponent(query) + "&source=" + source)
            .then(answer => ({ sets: answer.sets }), error => ({ error: error }))
            .then(result => { if (mine === round) set(source, result) })
    }
    function set(source, result) {
        const next = Object.assign({}, results)
        if (result)
            next[source] = result
        else
            delete next[source]
        results = next
    }
    function filterName(f) {
        if (Tr.has("filter." + f.name))
            return Tr.filterLong(f.name)
        const w = f.wavelength
        return w ? f.name + " (" + Tr.t(w > 750 ? "light.infrared" : w < 400 ? "light.ultraviolet" : "light.visible") + ")" : f.name
    }
    function download(found, filters, limit) {
        if (Store.job?.state === "running") {
            Ui.toast(Tr.t("err.busy"), { error: true })
            return Promise.resolve()
        }
        // Une image déjà empilée ne se mélange pas à des photos : elle a son propre projet
        const apart = !Store.project || (Store.project.counts.light > 0 && found.kind === "finished")
        const name = Tr.t("archive.project", { name: found.title, source: Tr.t("source." + found.source) })
        const project = apart ? Net.attempt(Store.createProject(name)) : Promise.resolve(Store.project)
        return project.then(p => {
            if (!p)
                return undefined
            const body = { set: found.id, filters: filters, per_filter: limit }
            return Store.startJob(Net.post(Store.path("/archives"), body)).then(ok => { if (ok) Store.go("sort") })
        })
    }
}
