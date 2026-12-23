import QtQuick
import QtTest
import AstroCraft

// Dans l'écran des palettes, un cran avance d'une rangée de tuiles.
Item {
    id: place
    width: 800
    height: 600

    Component { id: side; ScrollPage { width: 380; height: 420; margin: 18; PalettePanel { } } }

    Project {
        name: "MolettePalettes"
        when: windowShown

        function rows(view) { // hauts des tuiles, une fois chacun
            const found = new Set()
            const visit = item => {
                for (const child of item.children) {
                    if (child instanceof PaletteCard)
                        found.add(Math.round(child.mapToItem(view.contentItem, 0, 0).y))
                    else
                        visit(child)
                }
            }
            visit(view.contentItem)
            return Array.from(found).sort((a, b) => a - b)
        }
        function test_une_rangee_par_cran() {
            Store.setProject(Object.assign({}, Store.project, { palettes: ["SHO", "GOLD", "FORAXX", "BLUEGOLD", "HSO", "HOS", "OHS", "NATURAL", "HOO", "CUSTOM", "MONO"] }))
            const view = createTemporaryObject(side, place)
            tryVerify(() => rows(view).length === 6)
            wait(200)
            const tops = rows(view)
            for (let i = 1; i <= 3; i++) {
                mouseWheel(view, 150, 200, 0, -120)
                wait(300)
                compare(Math.round(view.contentY), tops[i] - tops[0])
            }
        }
    }
}
