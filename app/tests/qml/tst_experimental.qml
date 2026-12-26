import QtQuick
import AstroCraft

// Options expérimentales : éteintes au départ, elles cachent tout ce qui mène au télescope.
Item {
    id: place
    width: 1200
    height: 900

    Component { id: steps; StepBar { width: 400 } }
    Component { id: home; HomePage { width: 1200; height: 900 } }

    Project {
        name: "Experimental"
        when: windowShown

        function topics(item) {
            const own = item instanceof ChoiceCard && item.visible ? [item.topic] : []
            return Array.from(item.children ?? []).reduce((all, c) => all.concat(topics(c)), own)
        }
        function tabs(item) {
            const own = item instanceof StepTab && item.visible ? [item.number + item.step] : []
            return Array.from(item.children ?? []).reduce((all, c) => all.concat(tabs(c)), own)
        }
        function test_etape_capturer() {
            const bar = createTemporaryObject(steps, place)
            const without = ["1sort", "2stack", "3develop", "4share"], all = ["1capture", "2sort", "3stack", "4develop", "5share"]
            compare(tabs(bar), without)
            Store.saveSettings({ experimental: true })
            compare(tabs(bar), all)
            Store.saveSettings({ experimental: false })
            compare(tabs(bar), without)
            Store.step = "capture" // jamais coincé sur un écran sans onglet
            compare(tabs(bar), all)
            Store.step = "stack"
            compare(tabs(bar), without)
        }
        function test_choix_du_telescope() {
            const page = createTemporaryObject(home, place)
            tryVerify(() => topics(page).length > 0)
            compare(topics(page), ["photos", "archives"])
            Store.saveSettings({ experimental: true })
            tryVerify(() => requests("settings").some(r => r.method === "PUT" && r.body.experimental === true))
            compare(topics(page), ["photos", "gallery", "telescope", "simulator", "archives"])
            Store.saveSettings({ experimental: false })
            compare(topics(page), ["photos", "archives"])
        }
    }
}
