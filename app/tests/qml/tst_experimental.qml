import QtQuick
import AstroCraft

// Options expérimentales : éteintes au départ, elles cachent les trois choix du télescope à l'accueil.
Item {
    id: place
    width: 1200
    height: 900

    Component { id: home; HomePage { width: 1200; height: 900 } }

    Project {
        name: "Experimental"
        when: windowShown

        function topics(item) {
            const own = item instanceof ChoiceCard && item.visible ? [item.topic] : []
            return Array.from(item.children ?? []).reduce((all, c) => all.concat(topics(c)), own)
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
