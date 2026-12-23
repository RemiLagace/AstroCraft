pragma Singleton
import QtQuick

// Photos gardées dans un télescope intelligent : recherche et copie, gardées d'un écran à l'autre.
QtObject {
    id: gallery
    // Sur un téléphone, une vidéo copiée serait enfermée dans l'application : seuls les FITS servent
    readonly property bool phone: Qt.platform.os === "android" || Qt.platform.os === "ios"
    property bool searching: false
    property string host: ""
    property var sets: null
    property var error: null
    property int round: 0

    /// Une adresse inscrite à la main sert d'abord ; si elle a changé, on cherche sur le réseau.
    function search(typed) {
        const mine = ++round
        const wanted = typed ?? Local.galleryHost
        searching = true
        sets = null
        error = null
        Net.post("gallery", { host: wanted || null }).then(found => {
            if (mine !== round)
                return
            if (typed)
                Local.galleryHost = typed
            host = found.host
            sets = found.sets.map(useful).filter(s => s.kinds.length > 0)
            searching = false
        }).catch(e => {
            if (mine !== round)
                return
            if (wanted && !typed) {
                search("")
                return
            }
            error = e
            searching = false
        })
    }
    function useful(found) {
        if (!phone)
            return found
        const kinds = found.kinds.filter(k => ["photos", "stacked"].includes(k.name))
        return Object.assign({}, found, { kinds: kinds })
    }
    function title(found) {
        const key = "gallery.name." + found.name
        return Tr.has(key) ? Tr.t(key) : found.name.replace(/_/g, " ")
    }
    /// Soleil et Lune : « Embellir » est réglé pour le ciel profond et les abîme.
    function bright(found) { return /^(Solar|Lunar)_/.test(found.name) && found.kinds.some(k => k.name === "photos") }

    function copy(found, kinds) {
        if (Store.job?.state === "running") {
            Ui.toast(Tr.t("err.busy"), { error: true })
            return Promise.resolve()
        }
        const project = Store.project ? Promise.resolve(Store.project) : Net.attempt(Store.createProject(title(found)))
        return project.then(p => {
            if (!p)
                return undefined
            return Store.startJob(Net.post(Store.path("/gallery"), { set: found.id, kinds: kinds })).then(ok => { if (ok) Store.go("sort") })
        })
    }
    /// Copie finie, ou arrêtée en route : les photos déjà reçues sont alors lues quand même.
    function copied(job) {
        if (job.project !== Store.projectId)
            return
        if (job.state !== "done") {
            Store.addFolder(null)
            return
        }
        // Sur un téléphone, ce dossier n'est visible que d'AstroCraft
        Ui.toast(phone ? Tr.t("job.done") : Tr.tn("gallery.done", job.result.files, { folder: job.result.folder }))
        if (job.result.failed)
            Ui.toast(Tr.tn("gallery.failed", job.result.failed))
    }
}
