import QtQuick
import AstroCraft

// « Vitesse d'abord » : éteint au départ, avec un avertissement une fois allumé.
Item {
    id: place
    width: 400
    height: 900

    Component { id: recipe; RecipeFile { width: 380 } }

    Project {
        name: "Vitesse"
        when: windowShown

        function warnings(item) {
            const own = item.text === Tr.t("speed.warning") && item.glyph && item.visible ? 1 : 0
            return own + Array.from(item.children ?? []).reduce((n, c) => n + warnings(c), 0)
        }
        function test_avertit_une_fois_allume() {
            const page = createTemporaryObject(recipe, place)
            compare(Store.settings.fast, false)
            compare(warnings(page), 0)
            Store.chooseSpeed(true)
            tryVerify(() => requests("settings").filter(r => r.method === "PUT").length > 0)
            compare(requests("settings").filter(r => r.method === "PUT").pop().body, { fast: true })
            tryCompare(Store.settings, "fast", true)
            compare(warnings(page), 1)
            Store.chooseSpeed(false)
            tryVerify(() => Store.settings.fast === false)
            compare(warnings(page), 0)
        }
    }
}
