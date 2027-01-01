import QtQuick
import AstroCraft

// Suivi d'une capture : l'image se refait quand des photos arrivent, sans gêner le reste.
Item {
    id: place
    width: 1000
    height: 700

    Component { id: card; GallerySet { width: 900 } }

    Project {
        name: "Suivi"
        when: windowShown

        function cleanup() {
            Follow.timer.stop()
            Follow.state = null
        }
        function tell(path, body) {
            let sent = false
            Net.post("fake/" + path, body).then(() => sent = true)
            tryVerify(() => sent)
        }
        /// Le moteur a reçu `received` photos ; l'interface le relit tout de suite.
        function arrive(received, more) {
            tell("follow", Object.assign({ project: "essai", set: "a", name: "M_31", state: "waiting", received: received, total: received, error: null }, more))
            let read = false
            Follow.poll().then(() => read = true)
            tryVerify(() => read)
        }
        function done(state, more) {
            tell("job", Object.assign({ id: "9", kind: "follow", project: "essai", state: state, progress: 1,
                step: { code: "starting", params: {} }, error: null, result: null }, more))
            tryVerify(() => Store.job?.state === state)
        }
        function stacks() { return requests("/follow/stack").length }
        function begin() {
            tell("job", {}) // celle du test précédent est peut-être encore en mémoire
            Store.watchJob()
            tryVerify(() => Store.job?.state !== "running")
            let started = false
            Follow.start({ id: "a", name: "M_42" }).then(() => started = true)
            tryVerify(() => started)
            verify(Follow.mine)
        }

        function test_les_photos_du_soleil_ne_se_suivent_pas() {
            const photos = [{ name: "photos", count: 3, bytes: 10, chosen: true }]
            const make = (name, kinds) => createTemporaryObject(card, place, { found: { id: "z", name: name, date: "2026-12-20T03:12:00Z", preview: false, kinds: kinds } })
            verify(make("M 31", photos).followable)
            verify(!make("Solar_photo", photos).followable)
            verify(!make("M 31", [{ name: "pictures", count: 1, bytes: 10, chosen: true }]).followable)
        }
        function test_une_autre_cible_a_son_propre_projet() {
            let read = false
            Store.framesOnce().then(() => read = true)
            tryVerify(() => read)
            verify(Follow.joins({ name: "M_42" }), "le même objet, écrit autrement")
            verify(!Follow.joins({ name: "M 45" }))
            let tried = false
            Follow.start({ id: "b", name: "M 45" }).then(() => tried = true)
            tryVerify(() => tried)
            compare(requests("projects").filter(r => r.method === "POST").map(r => r.body.name), ["M 45"])
            compare(requests("projects/essai/follow").length, 0, "jamais dans le projet de M 42")
            compare(requests("projects/neuf/follow").length, 1)
        }
        function test_un_projet_vide_recoit_la_premiere_cible() {
            Store.setProject(Object.assign({}, Store.project, { counts: Object.assign({}, Store.project.counts, { light: 0 }) }))
            verify(Follow.joins({ name: "M 45" }))
        }
        function test_une_image_par_arrivee() {
            begin()
            arrive(1)
            compare(stacks(), 0, "une photo ne s'empile pas")
            compare(Follow.image, Tr.t("follow.first"))
            arrive(2)
            tryVerify(() => stacks() === 1)
            tryVerify(() => Follow.working)
            arrive(5)
            compare(stacks(), 1, "un calcul à la fois")
            done("done", { result: { built: [{ filter: "RGB", count: 2 }] } })
            tryCompare(Follow, "count", 2)
            arrive(5)
            tryVerify(() => stacks() === 2, 3000, "les photos arrivées pendant le calcul")
            done("done", { result: { built: [{ filter: "RGB", count: 5 }] } })
            tryCompare(Follow, "count", 5)
            arrive(5)
            arrive(5)
            compare(stacks(), 2, "rien de neuf")
        }
        function test_partager_garde_l_image() {
            begin()
            Store.step = "share"
            arrive(4)
            compare(stacks(), 0)
            compare(Follow.image, Tr.t("follow.held"))
            Store.step = "develop"
            arrive(4)
            tryVerify(() => stacks() === 1)
        }
        function test_un_echec_attend_la_photo_suivante() {
            begin()
            arrive(2)
            tryVerify(() => Follow.working)
            done("error", { error: { code: "align_failed", params: { filter: "RGB" } } })
            tryVerify(() => Follow.trouble !== null)
            arrive(2)
            compare(stacks(), 1)
            arrive(3)
            tryVerify(() => stacks() === 2)
        }
        function test_arreter() {
            begin()
            arrive(2)
            tryVerify(() => Follow.working)
            Follow.stop()
            verify(!Follow.on)
            tryVerify(() => requests("follow/stop").length === 1 && requests("job/cancel").length === 1)
            begin()
            arrive(2)
            tryVerify(() => Follow.working)
            done("cancelled")
            tryVerify(() => !Follow.on, 3000, "annuler le calcul arrête le suivi")
        }
        function test_le_telescope_se_tait() {
            begin()
            arrive(0, { state: "lost" })
            compare(Follow.received, Tr.t("follow.lost"))
            verify(Follow.on)
            arrive(0, { state: "error", error: { code: "disk_full", params: { need: 2, free: 1 } } })
            verify(!Follow.on)
        }
    }
}
