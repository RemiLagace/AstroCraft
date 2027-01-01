pragma Singleton
import QtQuick

// Suivi d'une capture : le moteur copie les photos à mesure, et l'image se refait avec celles qui sont arrivées.
QtObject {
    id: follow

    property var state: null // {project, set, name, state: copying|waiting|lost|error, received, total, error}
    property int stacked: 0 // photos reçues quand l'image a été refaite pour la dernière fois
    property int count: 0 // photos dans cette image
    property real made: 0 // heure de cette image
    property var trouble: null // pourquoi la dernière image n'a pas pu se faire
    property bool asking: false
    property int round: 0 // une réponse partie avant l'arrêt ne doit pas le défaire

    readonly property bool on: state !== null
    readonly property bool mine: on && state.project === Store.projectId
    /// À l'étape Partager, l'image ne change plus : sinon, il n'y aurait jamais un moment pour l'enregistrer.
    readonly property bool held: on && Store.step === "share"
    readonly property bool working: Store.job?.kind === "follow" && Store.job.state === "running"
    /// Le dossier de l'objet est suivi dans ce projet.
    function follows(found) { return mine && state.set === found.id }

    readonly property Timer timer: Timer {
        interval: 2000
        onTriggered: follow.poll()
    }
    readonly property Connections jobs: Connections {
        target: Store
        function onJobDone(job) { if (job.kind === "follow") follow.finished(job) }
    }

    /// Le projet ouvert est-il celui de cet objet, ou encore vide ? Après un changement de cible, les photos de l'une
    /// iraient sinon dans le projet de l'autre.
    function joins(found) {
        const same = name => String(name ?? "").replace(/[\s_]+/g, "").toLowerCase()
        const lights = (Store.frames ?? []).filter(f => f.kind === "light")
        return Store.hasProject && (Store.project.counts.light === 0 || lights.some(f => same(f.object) === same(found.name)))
    }
    /// Dans le projet ouvert si c'est celui de cet objet, sinon dans un nouveau.
    function start(found) {
        const known = Store.hasProject ? Net.attempt(Store.framesOnce()) : Promise.resolve()
        return known.then(() => joins(found) ? Store.project : Net.attempt(Store.createProject(Gallery.title(found)))).then(p => {
            if (!p)
                return undefined
            return Net.attempt(Net.post(Store.path("/follow"), { set: found.id })).then(started => {
                if (!started)
                    return
                ++round
                stacked = 0
                count = 0
                made = 0
                trouble = null
                state = started
                timer.restart()
                Store.go(Store.built.length ? "develop" : "sort")
            })
        })
    }
    function stop(quiet) {
        const silent = quiet || working // l'arrêt du calcul l'annonce déjà
        ++round
        timer.stop()
        state = null
        Net.attempt(Net.post("follow/stop"))
        if (working)
            Store.cancelJob()
        if (!silent)
            Ui.toast(Tr.t("follow.stopped"))
    }
    function poll() {
        const mine = round
        return Net.get("follow").catch(() => state).then(next => {
            if (mine !== round)
                return
            state = next
            if (!next)
                return
            if (next.state === "error") {
                Ui.toast(Net.errorText(next.error), { error: true })
                stop(true)
                return
            }
            stack()
            timer.restart()
        })
    }
    /// Refait l'image si des photos sont arrivées et que rien d'autre ne calcule.
    function stack() {
        if (asking || held || state.received < 2 || state.received === stacked || Store.job?.state === "running")
            return
        const received = state.received, project = state.project, mine = round
        asking = true
        Recipe.flush().then(() => Net.post(Store.path("/follow/stack", project))).then(() => {
            asking = false
            if (mine === round)
                stacked = received
            Store.buildStarted = Date.now()
            Store.watchJob()
        }).catch(e => {
            asking = false
            if (e?.code !== "busy") // sinon, le prochain tour réessaiera
                trouble = e
        })
    }
    function finished(job) {
        if (job.state === "cancelled") {
            if (on)
                stop(true)
            return
        }
        trouble = job.state === "error" ? job.error : null
        if (!on || !Store.restacked(job))
            return
        const first = made === 0
        count = job.result.built.reduce((n, b) => n + b.count, 0)
        made = Date.now()
        if (first && mine && ["sort", "stack"].includes(Store.step))
            Store.go("develop")
    }

    // ----------------------------------------------------------- en mots

    readonly property string received: !on ? "" : state.state === "lost" ? Tr.t("follow.lost")
        : Tr.tn(state.received < state.total ? "follow.received" : "follow.waiting", state.received, { name: state.name.replace(/_/g, " "), total: state.total })
    readonly property string image: !on ? "" : working ? Tr.step(Store.job.step) : trouble ? Net.errorText(trouble) : held ? Tr.t("follow.held")
        : made ? Tr.tn("follow.image", count, { time: Tr.clock(made) }) : Tr.t("follow.first")
}
