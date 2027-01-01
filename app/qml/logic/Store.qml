pragma Singleton
import QtQuick

// État partagé : réglages, projet ouvert, tâche en cours, écran affiché.
QtObject {
    id: store

    property bool started: false
    property var trouble: null // moteur injoignable au démarrage
    property var info: null
    readonly property string version: !info ? "" : Tr.t(info.commit ? "home.version.commit" : "home.version", info)
    property var settings: ({})
    property var catalogue: null // catalogue d'étoiles : {ready, bytes, received, method}
    property string step: "home"
    property int ticket: 0 // la dernière demande de navigation l'emporte
    signal arrived()

    property var project: null
    property var frames: null
    // Parties du projet qui ne changent que si leur contenu change : les listes qui en
    // dépendent ne sont pas refaites pendant qu'on glisse un curseur.
    property var filters: []
    property var built: []
    property var steps: []
    property var styles: ({})
    property var palettes: []
    property var lanes: []
    property var heavyFilters: [] // résultats déjà prêts de chaque filtre, suivis pendant l'empilement

    property var job: null
    property var lastBuild: ({})
    signal jobDone(var job)

    readonly property bool hasProject: project !== null
    readonly property string projectId: project?.id ?? ""

    // ----------------------------------------------------------- démarrage

    function start() {
        trouble = null
        Promise.all([Net.get("info"), Net.get("settings")]).then(got => {
            info = got[0]
            settings = got[1]
            Texts.choose(settings.language ?? "")
            started = true
            Scope.poll()
            watchJob()
            loadCatalogue()
        }).catch(e => trouble = e)
    }
    function loadCatalogue() { return Net.get("catalogue").then(found => catalogue = found).catch(() => null) }
    /// Comment reconnaître les étoiles : « shape » ou « catalogue ». Le projet ouvert peut être à recalculer.
    function chooseStars(method) {
        return saveSettings({ star_method: method }).then(loadCatalogue).then(() => Net.attempt(reloadProject()))
    }
    /// La vitesse avant l'image identique partout. Le projet ouvert peut être à recalculer.
    function chooseSpeed(fast) {
        return saveSettings({ fast: fast }).then(() => Net.attempt(reloadProject()))
    }
    function fetchCatalogue() { return startJob(Net.post("catalogue")) }
    function removeCatalogue() {
        return Net.attempt(Net.del("catalogue")).then(loadCatalogue).then(() => Net.attempt(reloadProject()))
    }
    function saveSettings(changes) {
        settings = Object.assign({}, settings, changes)
        if ("language" in changes)
            Texts.choose(changes.language ?? "")
        return Net.attempt(Net.put("settings", changes)).then(saved => {
            if (saved)
                settings = saved
        })
    }

    // ----------------------------------------------------------- navigation

    /// `id` absent : même projet ; `null` : aucun projet.
    function go(where, id) {
        const wanted = where === "home" ? null : id === undefined ? project?.id ?? null : id
        const mine = ++ticket
        Ui.toasts?.clearErrors()
        return Recipe.flush().then(() => wanted && wanted !== project?.id ? Net.get(path("", wanted)) : null).then(opened => {
            if (mine !== ticket)
                return
            if (opened || !wanted)
                setProject(opened)
            if (project)
                Recipe.load()
            step = where
            arrived()
        }).catch(e => {
            Ui.toast(Net.errorText(e), { error: true })
            if (mine === ticket)
                go("home")
        })
    }

    /// Étape terminée : cochée dans la barre des étapes.
    function stepDone(name) {
        if (!project)
            return false
        switch (name) {
        case "capture": return project.counts.light > 0
        case "sort": return project.counts.kept > 0 && project.built.length > 0
        case "stack": return project.heavy.ready
        }
        return false
    }
    /// Crée un projet à partir d'une recette ou d'une image AstroCraft.
    function openRecipe(file) {
        return Net.attempt(Net.upload("recipes/open", file)).then(answer => {
            if (!answer)
                return
            if (!answer.same_algorithms)
                Ui.toast(Tr.t(answer.fast ? "recipe.fast" : "recipe.otherversion"))
            go("sort", answer.project?.id ?? answer.project)
        })
    }

    // ----------------------------------------------------------- projet

    function path(rest, id) { return "projects/" + encodeURIComponent(id ?? projectId) + (rest ?? "") }

    function keep(name, value) {
        if (JSON.stringify(store[name]) !== JSON.stringify(value))
            store[name] = value
    }
    function setProject(next) {
        if (project?.id !== next?.id)
            frames = null
        project = next
        keep("filters", next?.filters ?? [])
        keep("built", next?.built ?? [])
        keep("steps", next?.steps ?? [])
        keep("styles", next?.styles ?? {})
        keep("palettes", next?.palettes ?? [])
        keep("heavyFilters", next?.heavy.filters ?? [])
        keep("lanes", heavyFilters.map(f => f.filter))
    }
    function reloadProject() {
        if (!project)
            return Promise.resolve()
        const id = project.id
        return Net.get(path()).then(p => { if (project?.id === id) setProject(p) })
    }
    /// Pendant l'empilement, seuls les voyants sont relus : le reste du projet attend la fin.
    function followBuild() {
        const id = projectId
        return Net.get(path()).then(p => {
            if (projectId === id && stacking && !p.heavy.error)
                keep("heavyFilters", p.heavy.filters)
        }).catch(() => null) // le prochain relevé recommencera
    }
    function patchProject(changes) {
        const id = project.id
        return Net.patch(path(), changes).then(p => {
            if (project?.id === id)
                setProject(p)
            return p
        })
    }
    function createProject(name) {
        return Net.post("projects", { name: name }).then(p => {
            setProject(p)
            return p
        })
    }
    /// À la corbeille, ou effacé là où il n'y en a pas. Si la corbeille refuse, le projet reste : jamais effacé à la place.
    function removeProject(id) {
        const gone = Device.hasTrash
            ? Net.post(path("/close", id)).then(p => Device.moveToTrash(p.path) ? null : Promise.reject({ code: "trash_failed", params: p }))
            : Net.del(path("", id))
        return Net.attempt(gone.then(() => {
            const all = Object.assign({}, lastBuild)
            delete all[id] // un nouveau projet peut reprendre ce nom
            lastBuild = all
            return true
        }))
    }
    function loadFrames() {
        const id = project.id
        return Net.get(path("/frames")).then(found => {
            if (project?.id === id)
                frames = found
            return frames
        })
    }
    function framesOnce() { return frames ? Promise.resolve(frames) : loadFrames() }
    function addFolder(folder) { return startJob(Net.post(path("/folders"), { path: folder })) }
    function build() {
        buildStarted = Date.now()
        return Recipe.flush().then(() => startJob(Net.post(path("/build"))))
    }
    property real buildStarted: 0

    // ----------------------------------------------------------- tâche longue

    function jobRunning(kind) {
        return job?.state === "running" && (!kind || job.kind === kind) && job.project === project?.id
    }
    /// Des photos se superposent, à la demande ou pendant le suivi d'une capture.
    readonly property bool stacking: jobRunning("build") || jobRunning("follow")
    /// Cette tâche a refait les piles du projet.
    function restacked(job) { return job.state === "done" && (job.kind === "build" || job.kind === "follow" && Boolean(job.result?.built)) }
    /// Le catalogue d'étoiles arrive : cette tâche n'appartient à aucun projet.
    readonly property bool receiving: job?.kind === "catalogue" && job.state === "running"
    property bool watching: false
    property int failures: 0
    readonly property Timer again: Timer {
        interval: 500
        onTriggered: store.look()
    }

    function watchJob() {
        if (watching)
            return Promise.resolve()
        watching = true
        failures = 0
        return look()
    }
    function look() {
        return Net.get("job").then(found => {
            failures = 0
            job = found
            if (stacking)
                followBuild()
            if (found?.state === "running")
                again.restart()
            else
                finish(found)
        }).catch(() => {
            if (++failures > 5)
                finish(null)
            else
                again.restart()
        })
    }
    function finish(done) {
        watching = false
        job = done
        if (!done)
            return
        if (restacked(done)) {
            const all = Object.assign({}, lastBuild)
            all[done.project] = done.result
            lastBuild = all
        }
        const everyone = done.kind === "catalogue" && project !== null // il sert à tous les projets
        if (done.kind === "catalogue")
            loadCatalogue()
        const mine = done.project === project?.id || everyone
        if (mine && !everyone && done.kind !== "export")
            frames = null
        Net.attempt(mine ? reloadProject() : Promise.resolve()).then(() => jobDone(done))
    }
    /// Lance une tâche puis la suit ; rend vrai si elle a démarré.
    function startJob(started) {
        return Net.attempt(started.then(() => true)).then(ok => ok ? watchJob().then(() => true) : false)
    }
    function cancelJob() { return Net.attempt(Net.post("job/cancel")) }
}
