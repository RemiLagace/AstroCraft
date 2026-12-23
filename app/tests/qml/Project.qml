import QtQuick
import QtTest
import AstroCraft

// Ouvre le projet du moteur factice avant chaque test.
TestCase {
    function requests(ending) {
        let found = null
        Net.get("fake/log").then(all => found = all.filter(r => r.path.endsWith(ending)))
        tryVerify(() => found !== null)
        return found
    }
    function init() {
        let ready = false
        Net.post("fake/reset").then(() => ready = true)
        tryVerify(() => ready)
        Recipe.timer.stop()
        Recipe.projectId = ""
        Recipe.unsaved = false
        Store.start()
        tryVerify(() => Store.started)
        ready = false
        Store.go("home").then(() => Store.go("stack", "essai")).then(() => ready = true)
        tryVerify(() => ready && Store.project !== null)
        ready = false
        Net.get("projects/essai").then(p => { // l'état du test précédent est encore en mémoire
            Store.setProject(p)
            Recipe.projectId = ""
            Recipe.load()
            ready = true
        })
        tryVerify(() => ready)
    }
}
