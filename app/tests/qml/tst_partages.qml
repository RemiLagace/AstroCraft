import QtQuick
import AstroCraft

// Images enregistrées : balayer vers la gauche découvre « Supprimer », sans rien effacer tout seul.
Item {
    id: place
    width: 400
    height: 700

    Component { id: list; SavedFiles { width: 380 } }
    Component { id: messages; Toasts { width: 400 } }

    Project {
        name: "Partages"
        when: windowShown

        function rows(item) {
            const own = item instanceof SavedFile ? [item] : []
            return Array.from(item.children ?? []).reduce((all, c) => all.concat(rows(c)), own)
        }
        function drag(item, by) {
            mousePress(item, item.width / 3, item.height / 2)
            for (let i = 1; i <= 10; ++i)
                mouseMove(item, item.width / 3 + by * i / 10, item.height / 2, 10)
            mouseRelease(item, item.width / 3 + by, item.height / 2)
        }
        function test_balayer() {
            const page = createTemporaryObject(list, place)
            tryVerify(() => rows(page).length === 2)
            const row = rows(page)[0]
            compare(row.swipe.position, 0)
            drag(row, -10) // un doigt qui tremble
            tryCompare(row.swipe, "position", 0)
            let asked = 0
            row.remove.connect(() => ++asked)
            drag(row, -150)
            tryVerify(() => row.swipe.position === -1)
            compare(asked, 0)

            Ui.toasts = createTemporaryObject(messages, place)
            mouseClick(row, row.width - 20, row.height / 2)
            compare(asked, 1)
            tryCompare(row.swipe, "position", 0)
            tryVerify(() => Ui.toasts.contentItem.children.length > 1) // la corbeille refuse un fichier absent
            compare(requests("exports/essai-1-web.jpg").length, 0)
            Ui.toasts = null
        }
        function test_revenu_a_l_accueil() {
            const page = createTemporaryObject(list, place)
            tryVerify(() => rows(page).length === 2)
            const before = requests("exports").length
            Store.setProject(null)
            page.load() // rappelé par une suppression qui finit après le retour à l'accueil
            wait(50)
            compare(requests("exports").length, before)
        }
    }
}
