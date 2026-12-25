import QtQuick
import QtQuick.Layouts
import QtTest
import AstroCraft

// Un cran de molette avance d'un élément, en douceur et sans dépasser les bouts.
Item {
    id: place
    width: 800
    height: 600

    Component {
        id: folders
        ListView {
            id: list
            width: 400
            height: 300
            model: 100
            delegate: FolderRow { required property int index; width: 400; text: "Dossier " + index }
            Wheel { view: list; least: 1 }
        }
    }
    Component { // titre, puis des tuiles sur deux colonnes, puis une grande image
        id: tiles
        ScrollPage {
            width: 800
            height: 600
            spacing: 18
            Txt { text: "Titre" }
            ColumnLayout {
                GridLayout {
                    columns: 2
                    rowSpacing: 8
                    Repeater { model: 12; Rectangle { implicitWidth: 200; implicitHeight: 142 } }
                }
            }
            Rectangle { implicitWidth: 100; implicitHeight: 2000 }
        }
    }
    Component { id: small; ScrollPage { width: 800; height: 600; Rectangle { implicitWidth: 100; implicitHeight: 100 } } }

    TestCase {
        name: "Molette"
        when: windowShown

        /// `part` : morceau de cran envoyé à la fois.
        function turn(view, notches, part) {
            const each = part ?? 120
            for (let i = 0; i < Math.abs(notches) * 120 / each; i++)
                mouseWheel(view, 200, 150, 0, notches < 0 ? each : -each)
            wait(500)
            return Math.round(view.contentY)
        }
        function test_un_dossier_par_cran() {
            const view = createTemporaryObject(folders, place)
            const row = view.itemAtIndex(1).y
            verify(row > 30)
            compare(turn(view, 1), row)
            compare(turn(view, 5), 6 * row) // des crans rapprochés s'ajoutent
            compare(turn(view, -2), 4 * row)
            compare(turn(view, -9), 0)
        }
        function test_une_rangee_de_tuiles_par_cran() {
            const view = createTemporaryObject(tiles, place)
            wait(50)
            const first = turn(view, 1)
            compare(turn(view, 1) - first, 150)
            compare(turn(view, 3) - first, 4 * 150)
            compare(turn(view, -1) - first, 3 * 150)
        }
        function test_une_tres_grande_image_se_parcourt() {
            const view = createTemporaryObject(tiles, place)
            wait(50)
            const before = turn(view, 8)
            verify(turn(view, 1) - before <= 450)
            compare(turn(view, 30), view.contentHeight - view.height)
        }
        /// Souris précise (Logitech, par exemple) : huit morceaux par cran, un seul élément.
        function test_un_cran_en_morceaux() {
            const view = createTemporaryObject(folders, place)
            const row = view.itemAtIndex(1).y
            compare(turn(view, 1, 15), row)
            compare(turn(view, 3, 15), 4 * row)
            compare(turn(view, -1, 15), 3 * row)
            compare(turn(view, 1, 30), 4 * row)
        }
        /// Relevé sur une vraie Logitech G502 X, sous Wayland : un « pavé tactile » qui envoie sept morceaux.
        function test_une_logitech_sous_wayland() {
            const view = createTemporaryObject(folders, place)
            const row = view.itemAtIndex(1).y
            const click = (way, slow) => {
                for (const part of [30, 15, 15, 15, 15, 15, 15]) {
                    touchpad.turn(view, -way * part, -way * Math.round(part / 7), Qt.NoScrollPhase)
                    wait(slow ? 80 : 5)
                }
            }
            for (let i = 1; i <= 5; i++) {
                click(1, i === 2)
                wait(300)
                compare(Math.round(view.contentY), i * row)
            }
            for (let i = 4; i >= 2; i--) {
                click(-1, false)
                wait(300)
                compare(Math.round(view.contentY), i * row)
            }
            for (let i = 0; i < 9; i++)
                click(1, false)
            wait(300)
            compare(Math.round(view.contentY), 11 * row)
        }
        /// Le doigt sur un vrai pavé tactile garde le défilement continu de Qt.
        function test_un_vrai_pave_tactile() {
            const view = createTemporaryObject(folders, place)
            const row = view.itemAtIndex(1).y
            touchpad.turn(view, 0, 0, Qt.ScrollBegin)
            wait(16) // Qt ignore un déplacement reçu dans la même milliseconde que le début
            for (let i = 0; i < 5; i++) {
                touchpad.turn(view, -32, -20, Qt.ScrollUpdate)
                wait(16)
            }
            touchpad.turn(view, 0, 0, Qt.ScrollEnd)
            wait(300)
            verify(view.contentY > 5 && Math.round(view.contentY) % row, "défilé de " + view.contentY)
        }
        function test_une_page_courte_ne_bouge_pas() {
            compare(turn(createTemporaryObject(small, place), 3), 0)
        }
    }
}
