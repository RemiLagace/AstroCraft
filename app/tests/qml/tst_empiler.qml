import QtQuick
import AstroCraft

// Empiler : chaque voyant s'allume dès que son résultat est prêt, sans attendre la fin du calcul.
Project {
    id: test
    name: "Empiler"
    when: windowShown
    width: 1000
    height: 600

    Component { id: lanes; Lanes { width: 900 } }

    function lamps(item) {
        const own = item instanceof Lamp && item.name !== Tr.t("lamp.calibration") ? [item.detail === Tr.t("lamp.reused")] : []
        return Array.from(item.children ?? []).reduce((all, c) => all.concat(lamps(c)), own)
    }
    /// Ce que répondra le moteur : les résultats prêts de chaque filtre, puis la tâche.
    function engine(ready, state) {
        const heavy = Object.assign({}, Store.project.heavy, { ready: ready.every(r => r.length === 3) })
        heavy.filters = heavy.filters.map((f, i) => Object.assign({}, f, {
            stack: ready[i].includes("stack"), optics: ready[i].includes("optics"), starless: ready[i].includes("starless")
        }))
        let sent = false
        Net.patch("projects/essai", { heavy: heavy }).then(() => Net.post("fake/job", {
            id: "1", kind: "build", project: "essai", state: state, progress: 0.5,
            step: { code: "stack.stack", params: { filter: "Ha", count: 2 } }, error: null, result: null
        })).then(() => sent = true)
        tryVerify(() => sent)
    }
    function test_les_voyants_suivent_le_calcul() {
        engine([[], []], "running")
        let opened = false
        Store.reloadProject().then(() => Store.watchJob()).then(() => opened = true)
        tryVerify(() => opened)
        const page = createTemporaryObject(lanes, test)
        tryVerify(() => lamps(page).length === 6)
        compare(lamps(page), [false, false, false, false, false, false])

        engine([["stack"], []], "running")
        tryVerify(() => lamps(page)[0], 3000, "pile prête")
        compare(lamps(page), [true, false, false, false, false, false])
        engine([["stack", "optics", "starless"], ["stack"]], "running")
        tryVerify(() => lamps(page)[3], 3000, "deuxième filtre")
        compare(lamps(page), [true, true, true, true, false, false])
        verify(Store.jobRunning("build"))

        engine([["stack", "optics", "starless"], ["stack", "optics", "starless"]], "done")
        tryVerify(() => Store.project.heavy.ready)
        compare(lamps(page), [true, true, true, true, true, true])
    }
}
