import QtQuick
import AstroCraft

// Supprimer un projet : la fenêtre dit ce qui partira. Si la corbeille refuse, rien n'est effacé à la place.
Item {
    id: place
    width: 1200
    height: 900

    Component { id: list; RecentProjects { width: 700 } }
    Component { id: messages; Toasts { width: 400 } }

    Project {
        name: "Supprimer"
        when: windowShown

        function init() { Texts.choose("fr") }
        function cleanupTestCase() { Texts.choose("") }
        function texts(item) {
            const own = item instanceof Txt && item.visible ? [item.text] : []
            return Array.from(item.children ?? []).reduce((all, c) => all.concat(texts(c)), own)
        }
        function find(item, text) {
            return item.text === text && item.clicked ? item : Array.from(item.children ?? []).reduce((found, c) => found ?? find(c, text), null)
        }
        function test_la_corbeille_refuse() {
            let ready = false
            Net.post("fake/reset").then(() => ready = true)
            tryVerify(() => ready)
            const page = createTemporaryObject(list, place, { projects: [{ id: "essai", name: "Essai", created: 1786000000, stacked: true }] })
            Ui.root = place
            Ui.toasts = createTemporaryObject(messages, place)
            find(page, "Supprimer Essai").clicked()

            let dialog = null
            tryVerify(() => dialog = find(place.Window.window.contentItem, "Supprimer"))
            tryVerify(() => dialog.enabled)
            const shown = texts(place.Window.window.contentItem).join("\n")
            for (const part of ["« Essai » ira dans la corbeille", "2,1\u202fGo", "12 photos prises", "1 image enregistrée partira", "Voisin"])
                verify(shown.includes(part), part)

            dialog.clicked()
            tryVerify(() => texts(Ui.toasts.contentItem).some(t => t.includes("rien n’a été supprimé") && t.includes("/projets/essai")))
            compare(requests("projects/essai").filter(r => r.method === "DELETE").length, 0)
            Ui.toasts = null
            Ui.root = null
        }
    }
}
