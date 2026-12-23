import QtQuick
import AstroCraft

Project {
    id: test
    name: "Trier"
    Component { id: title; GroupTitle { filter: "Ha" } }

    /// Sur un téléphone, « Oublier mes choix » passe sous le titre au lieu de s'écraser sur trois lignes.
    function test_le_lien_reste_sur_une_ligne_data() {
        return [{ tag: "téléphone", width: 328, below: true }, { tag: "ordinateur", width: 900, below: false }]
    }
    function test_le_lien_reste_sur_une_ligne(data) {
        Store.frames = [{ id: "a", kind: "light", filter: "Ha", keep: true, manual: true }]
        const group = createTemporaryObject(title, test.parent, { width: data.width })
        const [name, count, link] = [...group.children]
        tryVerify(() => link.visible && link.width > 0)
        compare(link.contentItem.lineCount, 1)
        compare(link.y >= name.y + name.height, data.below)
        verify(count.x + count.width <= data.width)
    }
}
