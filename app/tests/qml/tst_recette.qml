import QtQuick
import AstroCraft

Project {
    name: "Recette"

    function test_la_recette_part_des_valeurs_conseillees_puis_du_projet() {
        compare(Recipe.value.brightness, 60)
        compare(Recipe.value.saturation, 55)
        compare(Recipe.value.palette, "HOO")
    }
    function test_la_palette_attend_les_photos() {
        const full = Object.assign({}, Store.project, { recipe: {} })
        Recipe.projectId = ""
        Store.setProject(Object.assign({}, full, { palettes: ["MONO", "CUSTOM"] })) // projet encore vide
        Recipe.load()
        compare(Recipe.value.palette, "MONO")
        Store.setProject(full)
        Recipe.load()
        compare(Recipe.value.palette, "HOO")
        Recipe.edit({ palette: "MONO" }) // choisie, elle reste
        Recipe.load()
        compare(Recipe.value.palette, "MONO")
        Recipe.unsaved = false
    }
    function test_la_galerie_recoit_les_images_seulement() {
        const files = ["a-web.jpg", "a.jpg", "a.PNG", "a.tif", "a.json"].map(name => ({ name: name, path: "/x/" + name }))
        compare(Sharing.pictures(files), ["/x/a-web.jpg", "/x/a.jpg", "/x/a.PNG"])
        compare(Sharing.pictures(null), [])
        verify(!Device.hasAlbum) // un ordinateur garde ses images dans un dossier visible
    }
    function test_le_dernier_enregistrement_est_en_haut() {
        const file = name => ({ name: name, kind: name.endsWith("json") ? "recipe" : "jpeg" })
        const found = ["a-3.json", "a-3.jpg", "a-3-web.jpg", "a-2.json", "a-2-1080x2220.jpg", "a-2.jpg", "a-1.jpg", "a-1.json"]
        compare(Sharing.ordered(found.map(file)).map(f => f.name),
                ["a-3.jpg", "a-3-web.jpg", "a-3.json", "a-2-1080x2220.jpg", "a-2.jpg", "a-2.json", "a-1.jpg", "a-1.json"])
    }
    function test_elle_est_enregistree_une_fois_apres_une_pause() {
        for (let v = 10; v <= 30; v++)
            Recipe.change("brightness", v, "brightness")
        verify(Recipe.unsaved)
        compare(requests("projects/essai").filter(r => r.method === "PATCH").length, 0)
        tryVerify(() => !Recipe.unsaved, 2000)
        wait(100)
        const saved = requests("projects/essai").filter(r => r.method === "PATCH")
        compare(saved.length, 1)
        compare(saved[0].body.recipe.brightness, 30)
    }
    function test_flush_attend_le_dernier_reglage() {
        Recipe.change("brightness", 71)
        let done = false
        Recipe.flush().then(() => done = true)
        tryVerify(() => done)
        compare(requests("projects/essai").filter(r => r.method === "PATCH").pop().body.recipe.brightness, 71)
        compare(Store.project.recipe.brightness, 71)
    }
    function test_un_glissement_s_annule_d_un_coup() {
        Recipe.change("brightness", 61, "brightness")
        Recipe.change("brightness", 65, "brightness")
        Recipe.change("contrast", 40, "contrast")
        Recipe.undo()
        compare(Recipe.value.contrast, 35)
        Recipe.undo()
        compare(Recipe.value.brightness, 60)
        verify(!Recipe.canUndo)
        Recipe.redo()
        compare(Recipe.value.brightness, 65)
        Recipe.change("contrast", 41)
        verify(!Recipe.canRedo)
    }
    function test_toucher_une_etape_sautee_la_remet_en_marche() {
        Recipe.flip("tone")
        verify(Recipe.isOff("tone"))
        Recipe.change("contrast", 50)
        verify(!Recipe.isOff("tone"))
    }
    function test_un_style_regle_plusieurs_etapes() {
        Recipe.flip("colour")
        Recipe.useStyle("vivid")
        verify(Recipe.hasStyle("vivid"))
        verify(!Recipe.hasStyle("natural"))
        verify(!Recipe.isOff("colour"))
    }
    function test_mon_melange_part_de_la_palette_affichee() {
        Mixing.choose("CUSTOM")
        compare(Recipe.value.base, "HOO")
        compare(Mixing.part("OIII", 1), 1)
        Mixing.setPart("OIII", 1, 0.55)
        compare(Recipe.value.mix.OIII, [0, 0.55, 1])
        compare(Store.project.mixes.HOO.OIII, [0, 1, 1]) // la palette d'origine reste intacte
        Mixing.setVivid("red", 20)
        compare(Recipe.value.vivid.red, 20)
    }
}
