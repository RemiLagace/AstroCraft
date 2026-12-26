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
        function trash(item, name) {
            return item instanceof IconBtn && item.visible && item.text === Tr.t("share.deletefile", { name: name }) ? item
                : Array.from(item.children ?? []).reduce((found, c) => found ?? trash(c, name), null)
        }
        function button(text) {
            const look = item => item instanceof Btn && item.visible && item.text === text ? item
                : Array.from(item.children ?? []).reduce((found, c) => found ?? look(c), null)
            return look(place.Window.window.contentItem)
        }
        /// Un lecteur d'écran ne sait pas balayer : la corbeille se montre, et demande avant d'effacer pour de bon.
        function test_lecteur_d_ecran() {
            const name = "essai-1-web.jpg", width = Theme.width
            Theme.width = 400
            screenReader.turn(false)
            const page = createTemporaryObject(list, place)
            tryVerify(() => rows(page).length === 2)
            const row = rows(page)[0]
            tryVerify(() => !Device.reader)
            compare(trash(row, name), null)
            screenReader.turn(true)
            tryVerify(() => trash(row, name) !== null)

            let asked = 0
            row.remove.connect(() => ++asked)
            Ui.root = place
            Ui.toasts = createTemporaryObject(messages, place)
            row.forever = true // comme sur un téléphone
            trash(row, name).clicked()
            tryVerify(() => button(Tr.t("share.delete")) !== null)
            compare(asked, 0)
            button(Tr.t("common.cancel")).clicked()
            tryVerify(() => button(Tr.t("share.delete")) === null)
            compare(asked, 0)

            trash(row, name).clicked()
            tryVerify(() => button(Tr.t("share.delete")) !== null)
            button(Tr.t("share.delete")).clicked()
            compare(asked, 1)
            tryVerify(() => button(Tr.t("share.delete")) === null)

            row.forever = false // sur un ordinateur, la corbeille permet de la reprendre
            trash(row, name).clicked()
            compare(asked, 2)
            screenReader.turn(false)
            tryVerify(() => trash(row, name) === null)
            Ui.toasts = null
            Ui.root = null
            Theme.width = width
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
