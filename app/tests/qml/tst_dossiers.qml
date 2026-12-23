import QtQuick
import QtTest
import AstroCraft

// Choix d'un dossier : la liste doit se voir, sur un ordinateur comme sur un téléphone.
Item {
    id: place
    width: 1200
    height: 860
    Component { id: picker; FolderPicker { } }

    TestCase {
        name: "Dossiers"
        when: windowShown

        function cleanupTestCase() {
            Theme.width = 1200
            Theme.height = 800
        }
        function test_les_dossiers_se_voient_data() {
            return [{ tag: "ordinateur", width: 1200, height: 800 }, { tag: "petite fenêtre", width: 700, height: 500 },
                    { tag: "téléphone", width: 400, height: 860 }]
        }
        function test_les_dossiers_se_voient(size) {
            Theme.width = size.width
            Theme.height = size.height
            const dialog = picker.createObject(place)
            dialog.open()
            const list = findChild(dialog.contentItem, "folders")
            tryCompare(list, "count", 2)
            tryVerify(() => list.height > 150, 2000, "liste trop petite : " + list.height)
            const end = list.mapToItem(null, 0, list.height)
            verify(end.y <= size.height && dialog.height <= size.height)
            const row = list.itemAtIndex(1)
            verify(row.visible && row.mapToItem(list, 0, row.height).y <= list.height)
            dialog.close()
        }
    }
}
