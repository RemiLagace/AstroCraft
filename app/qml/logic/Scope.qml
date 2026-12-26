pragma Singleton
import QtQuick
import "plan.js" as Plan

// Télescope : état lu régulièrement, et choix de l'utilisateur, gardés d'un écran à l'autre.
QtObject {
    id: scope

    property var rig: null
    readonly property bool connected: rig?.connected ?? false
    /// Le télescope est une option expérimentale. Branché, ou son écran ouvert, il reste accessible sans elle.
    readonly property bool offered: Store.settings.experimental === true || connected || Store.step === "capture"
    readonly property var stages: (offered ? ["capture"] : []).concat(["sort", "stack", "develop", "share"])
    readonly property var session: rig?.session ?? null
    readonly property bool running: session?.state === "running"
    readonly property bool simulated: rig?.driver === "simulator"
    readonly property bool busy: Boolean(rig?.activity || rig?.mount?.slewing || rig?.camera?.exposing || rig?.focuser?.moving)

    property string stage: "target" // target, focus, shoot, ended
    property var targets: null
    property real targetsTime: 0
    property var target: null
    property string search: ""
    property bool pointing: false

    property real shotExposure: 5
    property string shotFilter: ""
    property bool retake: true
    property bool tested: false
    property var sizes: []
    property int seenShot: 0
    property var waiting: null // photo d'essai demandée : {since, started}

    property int minutes: 0
    property string kind: ""
    property var plan: []
    property bool held: false // après un arrêt d'urgence, on reste devant le télescope

    // ----------------------------------------------------------- lecture de l'état

    readonly property Timer timer: Timer {
        interval: Store.step === "capture" ? 1000 : 3000
        onTriggered: scope.poll()
    }
    function poll() {
        timer.stop()
        return Net.get("rig").catch(() => rig).then(next => {
            const before = rig
            rig = next
            if (next?.error && JSON.stringify(next.error) !== JSON.stringify(before?.error))
                Ui.toast(Net.errorText(next.error), { error: true })
            if (connected) {
                noteShot()
                timer.restart()
            }
            watchSession(before)
        })
    }
    /// Commande au télescope, puis relecture immédiate de son état.
    function command(path, body) {
        return Net.attempt(Net.post("rig/" + path, body).then(r => r ?? true)).then(ok => poll().then(() => ok))
    }
    function stop() {
        held = true
        command("stop").then(ok => { if (ok) Ui.toast(Tr.t("rig.stopped")) })
    }
    function trySimulator() {
        return Store.go("capture", null).then(() => connected ? true : command("connect", { driver: "simulator" }))
    }
    /// Attend la fin du geste en cours (déplacement, moteur de mise au point…).
    function idle(tries) {
        if ((tries ?? 0) > 120 || !(rig?.activity || rig?.focuser?.moving))
            return Promise.resolve()
        return Later.wait(500).then(() => poll()).then(() => idle((tries ?? 0) + 1))
    }

    // ----------------------------------------------------------- cible

    function targetName(x) { return Tr.named(x.name, x.id) }
    function loadTargets() {
        if (targets && Date.now() - targetsTime < 300000)
            return
        targetsTime = Date.now()
        Net.attempt(Net.get("targets?at=now")).then(found => {
            if (!found)
                return
            targets = found
            if (target)
                target = found.find(x => x.id === target.id) ?? target
        })
    }
    function choose(x) {
        if (target?.id !== x.id) {
            plan = []
            kind = ""
            sizes = []
            tested = false
        }
        target = x
    }
    function point() {
        pointing = true
        const ready = rig.mount?.parked ? command("unpark").then(ok => ok ? idle() : undefined) : Promise.resolve()
        ready.then(() => command("goto", { target: target.id })).then(ok => {
            pointing = false
            if (ok)
                stage = "focus"
        })
    }

    // ----------------------------------------------------------- photo d'essai

    function shoot() {
        waiting = { since: Date.now(), started: false }
        const body = { exposure: shotExposure }
        if (shotFilter)
            body.filter = shotFilter
        return command("shot", body).then(ok => {
            waiting = ok && waiting ? { since: waiting.since, started: true } : null
        })
    }
    function moveFocus(steps) {
        command("focus", { steps: steps }).then(ok => {
            if (ok && retake) // la photo de contrôle attend que le moteur ait fini
                idle().then(() => { if (stage === "focus") shoot() })
        })
    }
    function noteShot() {
        const n = rig.shot
        if (n && n !== seenShot) {
            seenShot = n
            if (waiting) { // sinon : image d'une séance, pas une photo d'essai
                waiting = null
                tested = true
                const size = (rig.last ?? session?.last)?.hfd
                if (size)
                    sizes = sizes.concat([size]).slice(-6)
            }
        }
        // Un cliché qui n'arrive jamais ne doit pas bloquer le bouton
        if (waiting && (waiting.started && !rig.activity || Date.now() - waiting.since > (shotExposure + 90) * 1000))
            waiting = null
    }

    // ----------------------------------------------------------- séance

    function makePlan() {
        kind = Plan.kindFor(rig, target, kind)
        if (!minutes)
            minutes = simulated ? 30 : 60
        plan = Plan.make(rig, kind, minutes)
    }
    function setRow(index, key, value) {
        const next = plan.map(p => Object.assign({}, p))
        next[index][key] = value
        plan = next
    }
    function startSession() {
        const project = Store.project ? Promise.resolve(Store.project) : Net.attempt(Store.createProject(targetName(target)))
        return project.then(p => {
            if (!p)
                return undefined
            const rows = plan.map(row => row.filter ? row : { exposure: row.exposure, count: row.count })
            return command("session", { project: p.id, target: target.id, plan: rows }).then(ok => {
                if (ok)
                    Local.session = p.id
            })
        })
    }
    function watchSession(before) {
        if (before?.session?.state !== "running" || !session || running)
            return
        stage = "ended"
        Ui.announce(Tr.t("session.ended"))
        const stay = held
        held = false
        if (session.error)
            Ui.toast(Net.errorText(session.error), { error: true })
        if (session.state === "error" || !session.frames || stay)
            return
        if (Store.step === "capture")
            collect()
        else
            Ui.toast(Tr.t("session.ended"), { action: Tr.t("session.sort"), run: () => collect() })
    }
    /// Relit les photos de la séance, puis passe au tri.
    function collect() {
        const id = Local.session || Store.projectId
        if (!id)
            return
        const project = Store.project?.id === id ? Promise.resolve(Store.project) : Net.attempt(Net.get(Store.path("", id)))
        project.then(p => p && Store.startJob(Net.post(Store.path("/folders", id), { path: p.path + "/captures" }))).then(started => {
            if (!started)
                return
            Local.session = ""
            stage = "target"
            Store.go("sort", id)
        })
    }
}
