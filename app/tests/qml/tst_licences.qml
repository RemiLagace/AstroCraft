import QtQuick
import QtTest
import AstroCraft

// Licences lues dans le programme : la liste, puis le texte complet de chacune.
TestCase {
    id: test
    name: "Licences"
    when: windowShown
    width: 400
    height: 700
    visible: true

    function initTestCase() { Texts.choose("fr") }
    function cleanupTestCase() { Texts.choose("") }

    function test_astrocraft_d_abord() {
        const first = Licenses.list()[0]
        compare(first.name, "AstroCraft")
        verify(Licenses.full(first)[0].includes("GNU AFFERO GENERAL PUBLIC LICENSE"))
    }
    function test_chaque_texte_est_dans_le_programme() {
        for (const item of Licenses.list())
            for (const name of item.texts)
                verify(Texts.license("texts/" + name).length > 0, item.name + " : " + name)
    }
    function test_lignes_recollees() {
        const all = Licenses.paragraphs("   TITRE\n\nune phrase\ncoupée\n\nCopyright A\nCopyright B\n  1. retrait\n\n\n")
        compare(all, ["TITRE", "une phrase coupée", "Copyright A\nCopyright B\n1. retrait"])
    }
    function test_la_liste_ouvre_le_texte() {
        Ui.root = test
        const dialog = Ui.open(licenses)
        const list = findChild(dialog.contentItem, "licenses")
        tryVerify(() => list.count > 100)
        const row = list.itemAtIndex(0)
        verify(row)
        compare(row.text, "Qt")
        tryVerify(() => list.headerItem.height > 100)
        tryCompare(list, "contentY", list.originY) // ouverte tout en haut
        row.clicked()
        let text = null
        tryVerify(() => text = findChild(test.Window.window.contentItem, "license") ?? findChild(dialog.parent, "license"))
        verify(text.count > 50)
        tryVerify(() => text.itemAtIndex(0)?.leftPadding >= 16)
        dialog.close()
    }
    Component { id: licenses; LicensesDialog { } }
}
