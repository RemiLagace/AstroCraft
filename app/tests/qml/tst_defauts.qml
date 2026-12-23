import QtQuick
import QtTest
import AstroCraft

// Pixels, traces et nuages : après un nouvel empilement, la liste est vidée puis relue.
Project {
    id: test
    name: "Defauts"
    when: windowShown
    width: 1200
    height: 900

    Component { id: pixels; PixelsPanel { } }
    Component { id: trails; TrailsPanel { } }
    Component { id: clouds; CloudsPanel { } }

    function test_la_liste_peut_disparaitre_data() {
        return [
            { tag: "pixels", panel: pixels, found: { photo: "a.fit", width: 1000, height: 600, choice: { dead: true, isolated: true, keep: [] },
                dead: [{ box: [10, 20, 10, 90], count: 71, kind: "dead" }], isolated: [{ box: [500, 300, 500, 300], count: 1, kind: "hot" }],
                total: { dead: 71, isolated: 1 } } },
            { tag: "traces", panel: trails, found: { photos: { a: { name: "a.fit", width: 1000, height: 600, filter: "Ha" }, b: { name: "b.fit", width: 1000, height: 600, filter: "Ha" } },
                trails: [{ photo: "a", line: [0, 0, 900, 500], half: 3 }, { photo: "b", line: [0, 500, 900, 0], half: 3 }], choice: { mask: true, keep: [] } } },
            { tag: "nuages", panel: clouds, found: { clouds: [{ photo: "a", name: "a.fit", filter: "Ha", width: 1000, height: 600, zones: ["0011", "0001"], veil: 0.4, part: 0.4 }],
                choice: { mask: true, keep: [] } } }
        ]
    }
    function test_la_liste_peut_disparaitre(row) {
        failOnWarning(/TypeError/)
        const panel = createTemporaryObject(row.panel, test, { width: 1000 })
        for (const found of [row.found, null, row.found, null]) {
            panel.data_ = found
            compare(panel.all.length > 0, found !== null)
            wait(50)
        }
    }
}
