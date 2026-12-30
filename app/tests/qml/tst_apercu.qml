import QtQuick
import AstroCraft

Project {
    id: test
    name: "Aperçu"
    property int answers: 0

    Component { id: steps; StepPanel { width: 360 } }
    Component { id: tiles; ChainNode { node: "tone"; width: 100; height: 90 } }
    Component { id: strips; ChainStrip { width: 360; height: 96 } }
    Component { id: stages; PhotoStage { width: 600; height: 400 } }
    LatestImage { id: latest; onDone: test.answers++ }
    LatestImage { id: broken; property int status: 0; onFailed: s => status = s }

    function shown(from) { return from.visible ? [from].concat(...Array.from(from.children).map(c => shown(c))) : [] }
    function body(v) { return JSON.stringify({ recipe: { brightness: v } }) }

    function test_seule_la_derniere_demande_compte() {
        answers = 0
        for (let v = 1; v <= 40; v++)
            latest.ask("projects/essai/preview", body(v))
        verify(latest.busy)
        tryVerify(() => !latest.busy)
        const sent = requests("/preview").map(r => r.body.recipe.brightness)
        compare(sent, [1, 40]) // la première, déjà partie, puis la plus récente
        compare(answers, 2)
    }
    function test_une_demande_identique_ne_part_pas() {
        latest.forget()
        latest.ask("projects/essai/preview", body(5))
        tryVerify(() => !latest.busy)
        latest.ask("projects/essai/preview", body(5))
        verify(!latest.busy)
        compare(requests("/preview").length, 1)
    }
    function test_une_erreur_ne_bloque_pas_la_suite() {
        broken.ask("projects/essai/preview", body(-1))
        tryCompare(broken, "status", 400)
        verify(!broken.busy)
        broken.ask("projects/essai/preview", body(8))
        tryVerify(() => !broken.busy)
        verify(Net.failure(0, "").code === "offline")
    }
    function test_les_entetes_donnent_taille_et_place() {
        Dev.enter(false)
        tryVerify(() => Dev.size !== null && !Dev.preview.busy)
        compare(Dev.size, [3000, 2000])
        compare(Dev.place.length, 7)
        compare(Dev.stateOf("light"), "fresh")
        compare(Dev.stateOf("tone"), "reused")
        Dev.active = false
    }
    function test_la_lueur_enlevee_se_regarde_depuis_le_fond_du_ciel() {
        const seen = () => JSON.parse(Dev.asked(Recipe.value)).view
        Recipe.edit({ gradient: 2, off: [] })
        Dev.node = "gradient"
        Dev.view = "light"
        Dev.lookGlow(true)
        compare(seen(), "glow")
        verify(Dev.later("palette") && !Dev.later("gradient"))
        Recipe.edit({ gradient: 0 }) // rien n'est enlevé : rien à montrer
        compare(seen(), "light")
        Recipe.edit({ gradient: 3 })
        compare(seen(), "glow")
        Dev.look(Dev.seen) // « Voir l'image finale »
        compare(seen(), undefined)
        Dev.lookGlow(true)
        Dev.select("light")
        compare(seen(), undefined)
        Dev.select("gradient")
        compare(seen(), undefined)
        Dev.node = "light"
    }
    function test_le_masque_se_regarde_depuis_les_etoiles_separees() {
        const seen = () => JSON.parse(Dev.asked(Recipe.value)).view
        Dev.select("starless")
        Dev.look("optics")
        Dev.lookMask(true)
        compare(seen(), "mask")
        verify(Dev.later("crop") && !Dev.later("starless"))
        Dev.look("optics") // l'œil d'une autre étape
        compare(seen(), "optics")
        Dev.lookMask(true)
        Dev.look(Dev.seen) // « Voir l'image finale »
        compare(seen(), undefined)
        Dev.lookMask(true)
        Dev.select("light")
        compare(seen(), undefined)
        Dev.select("starless")
        compare(seen(), undefined)
        // L'interrupteur n'est montré que dans cette étape
        const panel = createTemporaryObject(steps, test.parent) // un TestCase est invisible, et ses enfants aussi
        const button = () => shown(panel).find(i => i.Accessible.role === Accessible.CheckBox && i.text === Tr.t("develop.mask"))
        tryVerify(() => button() !== undefined)
        button().clicked()
        compare(seen(), "mask")
        verify(button().on)
        Dev.select("stack")
        compare(button(), undefined)
        Dev.select("light")
    }
    function test_une_zone_toute_blanche_se_voit_sur_sa_tuile() {
        const seen = () => JSON.parse(Dev.asked(Recipe.value)).view
        Recipe.edit({ contrast: 35, off: [] })
        Dev.enter(false)
        Dev.select("tone")
        const tile = createTemporaryObject(tiles, test.parent)
        const panel = createTemporaryObject(steps, test.parent)
        const mark = () => shown(tile).find(i => i.objectName === "alert")
        const white = () => shown(panel).find(i => i.objectName === "white").text
        const words = () => shown(panel).find(i => i.text !== undefined && i.glyph === "warn" && i.opacity > 0 && String(i.text).startsWith(Tr.t("develop.burnt.warning")))
        const button = () => shown(panel).find(i => i.Accessible.role === Accessible.CheckBox && i.text === Tr.t("develop.burnt"))
        tryVerify(() => Dev.thumbKey !== "" && !Dev.thumbBusy)
        compare([mark(), words()], [undefined, undefined])
        verify(!button().on)
        compare(white(), Tr.t("histogram.none"))
        const bars = shown(panel).filter(i => i.objectName === "bar") // les dernières, vides, gardent leur place
        compare(bars.length, 64)
        fuzzyCompare(bars[63].x + bars[63].width, bars[63].parent.width, 0.5)
        fuzzyCompare(bars[32].x, bars[32].parent.width / 2, 0.5)
        Recipe.edit({ contrast: 90 })
        tryCompare(Dev, "burntStep", "tone")
        verify(mark() !== undefined && words() !== undefined)
        verify(/[1-9]/.test(white())) // l'histogramme dit combien
        verify(tile.Accessible.name.includes(Tr.t("develop.burnt.short")))
        tile.node = "light" // les autres tuiles n'ont rien
        compare(mark(), undefined)
        tile.node = "tone"
        button().clicked()
        compare(seen(), "burnt")
        verify(!Dev.later("stars"))
        Recipe.edit({ contrast: 30 }) // corrigé : plus d'alerte, mais la vue reste jusqu'à ce qu'on la quitte
        tryCompare(Dev, "burntStep", "")
        compare([mark(), words()], [undefined, undefined])
        verify(button().on)
        button().clicked()
        compare(seen(), undefined)
        verify(!button().on)
        Dev.lookBurnt(true)
        Dev.select("palette") // une étape qui ne blanchit rien
        compare(seen(), undefined)
        Dev.select("light")
        compare(seen(), undefined)
        tryVerify(() => !Dev.preview.busy && !Dev.thumbBusy)
        Dev.active = false
    }
    function test_l_alerte_nomme_le_reglage_a_changer() {
        Recipe.edit({ contrast: 90, core: 50, off: [] })
        Dev.enter(false)
        Dev.select("tone")
        const panel = createTemporaryObject(steps, test.parent)
        const said = () => String(shown(panel).find(i => i.glyph === "warn" && i.opacity > 0 && String(i.text ?? "").startsWith(Tr.t("develop.burnt.warning")))?.text)
        tryCompare(Dev, "burntStep", "tone")
        verify(said().includes(Tr.t("param.contrast")))
        Recipe.edit({ core: 0 }) // protéger le cœur passe avant
        tryCompare(Dev, "burntStep", "light")
        Dev.select("light")
        tryVerify(() => said().includes(Tr.t("develop.burnt.core")))
        verify(shown(panel).some(i => i.name === "core" && i.limits))
        Recipe.edit({ core: 50, contrast: 35 })
        tryCompare(Dev, "burntStep", "")
        tryVerify(() => !Dev.preview.busy && !Dev.thumbBusy)
        Dev.active = false
    }
    function test_le_curseur_reste_en_place_sous_l_histogramme() {
        Recipe.edit({ contrast: 35, off: [] })
        Dev.enter(false)
        Dev.select("tone")
        tryVerify(() => !Dev.preview.busy && !Dev.thumbBusy && Dev.histogram !== null)
        const panel = createTemporaryObject(steps, test.parent, { width: 300 }) // l'étroit panneau d'un ordinateur
        const place = i => i.mapToItem(panel, 0, 0).y
        const slider = () => shown(panel).find(i => i.name === "contrast" && i.limits)
        const button = () => shown(panel).find(i => i.Accessible.role === Accessible.CheckBox && i.text === Tr.t("develop.burnt"))
        tryVerify(() => slider() !== undefined && place(slider()) > 0)
        const sky = Array(62).fill(5000)
        const seen = [[0, 0], [1, 2], [9000, 9000]].map(end => { // rien, presque rien, beaucoup de blanc
            Dev.histogram = sky.concat(end)
            waitForRendering(panel)
            return place(slider())
        })
        compare(seen, [seen[0], seen[0], seen[0]])
        verify(button() !== undefined && place(button()) < seen[0]) // sans faire défiler
        Dev.select("light")
        tryVerify(() => !Dev.preview.busy && !Dev.thumbBusy)
        Dev.active = false
    }
    function test_l_avertissement_ne_deplace_pas_les_curseurs_data() {
        return [{ tag: "ordinateur", wide: 1280 }, { tag: "téléphone", wide: 400 }]
    }
    function test_l_avertissement_ne_deplace_pas_les_curseurs(data) {
        const before = Theme.width
        Theme.width = data.wide
        Recipe.edit({ contrast: 35, core: 0, off: [] })
        Dev.enter(false)
        Dev.select("light")
        const panel = createTemporaryObject(steps, test.parent, { width: data.wide === 400 ? 372 : 303 })
        const slider = () => shown(panel).find(i => i.name === "core" && i.limits)
        const note = () => shown(panel).find(i => i.glyph === "warn" && String(i.text).startsWith(Tr.t("develop.burnt.warning")))
        const layout = () => [slider().mapToItem(panel, 0, 0).y, panel.implicitHeight]
        tryCompare(Dev, "burntStep", "light")
        tryVerify(() => slider() !== undefined && note()?.opacity === 1)
        waitForRendering(panel)
        const with_ = layout()
        if (data.wide > 900) // au-dessus des curseurs : rien à faire défiler
            verify(note().mapToItem(panel, 0, 0).y < with_[0])
        Recipe.edit({ core: 50 }) // corrigé : il se tait
        tryCompare(Dev, "burntStep", "")
        waitForRendering(panel)
        compare(layout(), with_)
        compare(note().opacity, 0)
        verify(shown(note()).filter(i => i.text && i.kind !== undefined).every(i => i.Accessible.ignored)) // ni lu à voix haute
        Theme.width = before
        tryVerify(() => !Dev.preview.busy && !Dev.thumbBusy)
        Dev.active = false
    }
    function test_un_style_protege_le_coeur() {
        Recipe.edit({ core: 0 })
        verify(!Recipe.hasStyle("natural"))
        Recipe.useStyle("natural")
        compare(Recipe.value.core, 50)
        verify(Recipe.hasStyle("natural"))
        Recipe.undo()
        compare(Recipe.value.core, 0)
        Recipe.edit({ core: 50 })
    }
    function test_au_telephone_l_alerte_se_voit_sans_faire_defiler() {
        Recipe.edit({ contrast: 90, off: [] })
        Dev.enter(false)
        Dev.select("styles") // la première tuile : « Contraste » est loin à droite
        const strip = createTemporaryObject(strips, test.parent)
        const edge = () => shown(strip).find(i => i.objectName === "alertEdge")
        tryCompare(Dev, "burntStep", "tone")
        tryVerify(() => edge() !== undefined)
        verify(edge().x > 180)
        edge().clicked()
        compare(Dev.node, "tone")
        tryVerify(() => edge() === undefined && shown(strip).some(i => i.objectName === "alert"))
        Dev.select("styles")
        tryVerify(() => edge() !== undefined)
        Recipe.edit({ contrast: 35 })
        tryCompare(Dev, "burntStep", "")
        compare(edge(), undefined)
        Dev.select("light")
        tryVerify(() => !Dev.preview.busy && !Dev.thumbBusy)
        Dev.active = false
    }
    function test_toucher_le_masque_garde_l_objet() {
        Recipe.edit({ zones: [[0.5, 0.5, 0.1]], keep: [], off: [] })
        Dev.enter(false)
        tryVerify(() => !Dev.preview.busy && Dev.place !== null)
        Dev.select("starless")
        const stage = createTemporaryObject(stages, test.parent)
        const view = shown(stage).find(i => i.tapped !== undefined)
        view.tapped(0.25, 0.5)
        compare(Recipe.value.keep.length, 0) // l'image finale : toucher ouvre la loupe
        verify(Dev.loupe !== null)
        Dev.loupe = null
        Dev.lookMask(true)
        view.tapped(0.25, 0.5)
        compare(Recipe.value.keep.length, 1)
        compare(Dev.loupe, null)
        Dev.setZone(0, [0.4, 0.4, 0.05])
        compare(Recipe.value.keep, [[0.4, 0.4, 0.05]])
        compare(Recipe.value.zones, [[0.5, 0.5, 0.1]]) // ceux du fond du ciel ne bougent pas
        compare(JSON.parse(Dev.asked(Recipe.value)).recipe.keep, [[0.4, 0.4, 0.05]])
        const panel = createTemporaryObject(steps, test.parent)
        const button = name => shown(panel).find(i => i.text === Tr.t(name) && i.clicked)
        tryVerify(() => button("develop.keep.add") !== undefined)
        button("zones.remove").clicked()
        compare(Recipe.value.keep, [])
        button("develop.keep.add").clicked()
        compare(Recipe.value.keep.length, 1)
        Recipe.undo()
        compare(Recipe.value.keep, [])
        Dev.select("light")
        tryVerify(() => !Dev.preview.busy && !Dev.zoomed.busy)
        Dev.active = false
    }
    /// Écran Embellir sur le masque des étoiles, loupe ouverte si `at` est donné.
    function onMask(keep, at) {
        Recipe.edit({ keep: keep, off: [] })
        Dev.enter(false)
        Dev.select("starless")
        Dev.lookMask(true)
        tryVerify(() => !Dev.preview.busy && Dev.place !== null)
        const stage = createTemporaryObject(stages, test.parent)
        if (at) {
            Dev.openLoupe(at[0], at[1])
            tryVerify(() => !Dev.zoomed.busy && Dev.paneShown !== null)
        }
        waitForRendering(stage)
        return stage
    }
    function leave() {
        Dev.loupe = null
        Recipe.edit({ keep: [] })
        Dev.select("light")
        tryVerify(() => !Dev.preview.busy && !Dev.zoomed.busy)
        Dev.active = false
    }
    function finger(stage, x, y, dx, dy) {
        const touch = touchEvent(stage)
        touch.press(1, stage, x, y).commit()
        for (let i = 1; i <= 8 && (dx || dy); i++)
            touch.move(1, stage, x + dx * i / 8, y + dy * i / 8).commit()
        touch.release(1, stage, x + dx, y + dy).commit()
    }
    function test_le_doigt_deplace_un_petit_cercle_data() {
        return [0.05, 0.02, 0.01].map(r => ({ tag: "rayon " + r, r: r }))
    }
    function test_le_doigt_deplace_un_petit_cercle(data) {
        const stage = onMask([[0.5, 0.5, data.r]])
        const circle = shown(stage).find(i => i.zone !== undefined)
        const at = circle.mapToItem(stage, circle.width / 2, circle.height / 2)
        finger(stage, at.x + 8, at.y + 8, 48, 32) // un doigt ne vise pas au pixel près
        const [x, y, r] = Recipe.value.keep[0]
        compare(Recipe.value.keep.length, 1)
        compare(r, data.r)
        verify(x > 0.55 && y > 0.55)
        leave()
    }
    function test_toucher_un_objet_dans_la_loupe_le_garde_data() {
        return [{ tag: "milieu", at: [0.5, 0.5] }, { tag: "coin", at: [0, 0] }, { tag: "bord", at: [1, 0.3] }]
    }
    function test_toucher_un_objet_dans_la_loupe_le_garde(data) {
        const stage = onMask([], data.at)
        const loupe = shown(stage).find(i => i.spot !== undefined)
        const corner = [0, 1].map(i => { // coin de l'image envoyée par le moteur
            const all = Dev.size[i], part = [loupe.wide, loupe.tall][i]
            return Math.floor(Math.min(Math.max(data.at[i] * all - part / 2, 0), all - part))
        })
        const frame = shown(stage).find(i => i.objectName === "pane") // sur la photo, le cadre montre la même partie
        fuzzyCompare(frame.x / frame.parent.width * Dev.size[0], corner[0], 0.6)
        fuzzyCompare(frame.y / frame.parent.height * Dev.size[1], corner[1], 0.6)
        const at = loupe.mapToItem(stage, 1 + 60, 1 + 40)
        finger(stage, at.x, at.y, 0, 0)
        compare(Recipe.value.keep.length, 1)
        const [x, y, r] = Recipe.value.keep[0]
        fuzzyCompare(x * Dev.size[0], corner[0] + 60, 0.6)
        fuzzyCompare(y * Dev.size[1], corner[1] + 40, 0.6)
        verify(r < 0.02) // plus petit que sur l'image entière
        finger(stage, at.x + 26, at.y - 14, 0, 0) // déjà gardé : pas de second cercle dessus
        compare(Recipe.value.keep.length, 1)
        leave()
    }
    function test_au_telephone_un_petit_cercle_tient_dans_la_loupe() {
        const stage = onMask([[0.5, 0.5, 0.01]], [0.5, 0.5])
        stage.width = 360
        stage.height = 260 // le reste de l'écran sert aux réglages
        const loupe = shown(stage).find(i => i.spot !== undefined)
        loupe.density = 2 // écran très fin : 2 pixels de l'image dans un point
        verify(loupe.wide > 280 && loupe.tall >= 150)
        verify(loupe.x >= 0 && loupe.x + loupe.width <= 360 && loupe.y + loupe.height <= 260)
        compare([Dev.pane[2], Dev.pane[3]], [loupe.wide * 2, loupe.tall * 2])
        const circle = shown(loupe).find(i => i.zone !== undefined)
        fuzzyCompare(circle.width, 30, 0.1)
        const at = loupe.mapToItem(stage, 1 + 40, 1 + 60)
        const corner = [Dev.pane[0], Dev.pane[1]]
        finger(stage, at.x, at.y, 0, 0)
        fuzzyCompare(Recipe.value.keep[1][0] * Dev.size[0], corner[0] + 80, 1)
        fuzzyCompare(Recipe.value.keep[1][1] * Dev.size[1], corner[1] + 120, 1)
        leave()
    }
    function test_au_telephone_la_loupe_laisse_le_lien_du_message() {
        const stage = onMask([], [0.5, 0.5])
        stage.width = 360
        const loupe = shown(stage).find(i => i.spot !== undefined)
        const link = shown(stage).find(i => i.text === Tr.t("develop.viewfinal"))
        for (const [height, room] of [[260, 140], [300, 170], [700, 200]]) {
            stage.height = height
            waitForRendering(stage)
            const at = link.mapToItem(stage, link.width / 2, link.height / 2);
            verify(!loupe.contains(loupe.mapFromItem(stage, at.x, at.y)))
            verify(loupe.tall >= room && loupe.y + loupe.height <= height - 56) // toujours utile, et les outils restent libres
        }
        finger(stage, link.mapToItem(stage, 20, 8).x, link.mapToItem(stage, 20, 8).y, 0, 0)
        verify(!Dev.mask)
        leave()
    }
    function test_glisser_dans_la_loupe_la_deplace() {
        const stage = onMask([], [0.45, 0.5])
        const loupe = shown(stage).find(i => i.spot !== undefined)
        const side = loupe.x, from = Dev.pane
        const at = loupe.mapToItem(stage, loupe.wide - 20, 80) // sous le bouton de fermeture
        finger(stage, at.x, at.y, -160, 24)
        compare([Dev.pane[0] - from[0], Dev.pane[1] - from[1]], [160, -24]) // l'image suit le doigt
        verify(Dev.loupe.x > 0.5)
        compare(loupe.x, side) // la loupe ne change pas de coin sous le doigt
        compare(Recipe.value.keep, [])
        tryVerify(() => !Dev.zoomed.busy)
        compare(Dev.paneShown, Dev.pane)
        finger(stage, at.x, at.y, 0, 0)
        compare(Recipe.value.keep.length, 1)
        const circle = shown(loupe).find(i => i.zone !== undefined)
        const middle = circle.mapToItem(stage, circle.width / 2, circle.height / 2)
        fuzzyCompare(middle.x, at.x, 1)
        const before = Recipe.value.keep[0], pane = Dev.pane
        finger(stage, middle.x - 6, middle.y - 6, -60, 30) // un cercle s'y glisse aussi, au pixel près
        fuzzyCompare((Recipe.value.keep[0][0] - before[0]) * Dev.size[0], -60, 0.6)
        fuzzyCompare((Recipe.value.keep[0][1] - before[1]) * Dev.size[1], 30, 0.6)
        compare(Dev.pane, pane)
        shown(stage).find(i => i.tapped !== undefined).tapped(0.2, 0.3) // sur l'image, toucher déplace la loupe ouverte
        compare(Dev.loupe.x, 0.2)
        compare(Recipe.value.keep.length, 1)
        leave()
    }
    function test_un_petit_cercle_se_deplace_par_son_centre() {
        Recipe.edit({ keep: [[0.5, 0.5, 0.05]], off: [] })
        Dev.enter(false)
        tryVerify(() => !Dev.preview.busy && Dev.place !== null)
        Dev.select("starless")
        const stage = createTemporaryObject(stages, test.parent)
        const circle = () => shown(stage).find(i => i.zone !== undefined && i.width > 0)
        tryVerify(() => circle() !== undefined && circle().width < 80)
        const drag = (x, y) => {
            mousePress(circle(), x, y)
            for (let i = 1; i <= 5; i++)
                mouseMove(stage, circle().mapToItem(stage, x, y).x + 8, circle().mapToItem(stage, x, y).y + 6)
            mouseRelease(stage)
        }
        const before = Recipe.value.keep[0]
        drag(circle().width / 2, circle().height / 2)
        compare(Recipe.value.keep[0][2], before[2]) // la taille ne change pas
        verify(Recipe.value.keep[0][0] > before[0] && Recipe.value.keep[0][1] > before[1])
        const moved = Recipe.value.keep[0]
        drag(circle().width * 0.854 + 4, circle().height * 0.854 + 4)
        verify(Recipe.value.keep[0][2] > moved[2]) // la poignée agrandit toujours
        fuzzyCompare(Recipe.value.keep[0][0], moved[0], 1e-9)
        Recipe.edit({ keep: [] })
        Dev.select("light")
        tryVerify(() => !Dev.preview.busy && !Dev.zoomed.busy)
        Dev.active = false
    }
    function test_auto_propose_un_cercle() {
        Recipe.edit({ gradient: 1 })
        Dev.auto_ = null
        Dev.enter(false)
        tryVerify(() => !Dev.preview.busy)
        Dev.select("gradient")
        compare(Dev.auto_, null)
        Recipe.edit({ gradient: 5, zones: [], off: [] })
        tryVerify(() => Dev.doubtful)
        Dev.setGradient(1)
        tryVerify(() => !Dev.preview.busy)
        verify(!Dev.doubtful) // l'avertissement ne vaut que pour « auto »
        Dev.setGradient(4)
        compare(Recipe.value.zones, [[0.3, 0.6, 0.2]])
        Recipe.edit({ zones: [[0.5, 0.5, 0.1]], gradient: 5 })
        Dev.setGradient(4)
        compare(Recipe.value.zones, [[0.5, 0.5, 0.1]]) // le cercle de l'utilisateur reste
        Dev.select("light")
        Dev.active = false
    }
    function test_le_cadre_ne_part_pas_pendant_le_recadrage() {
        Recipe.edit({ crop_left: 12 })
        Dev.node = "crop"
        compare(JSON.parse(Dev.asked(Recipe.value)).recipe.crop_left, 0)
        Dev.node = "light"
        compare(JSON.parse(Dev.asked(Recipe.value)).recipe.crop_left, 12)
    }
}
