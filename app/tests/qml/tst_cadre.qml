import QtTest
import "../../qml/logic/crop.js" as Crop
import "../../qml/logic/zones.js" as Zones
import "../../qml/logic/wallpaper.js" as Screen
import "../../qml/logic/plan.js" as Plan

TestCase {
    name: "Cadre, cercles, fond d'écran et plan"

    readonly property var whole: ({ l: 0, t: 0, r: 1, b: 1 })

    function test_le_cadre_reste_dans_l_image() {
        const q = Crop.moved({ l: 0.1, t: 0.1, r: 0.9, b: 0.9 }, 5, -5)
        fuzzyCompare(q.r, 1, 1e-9)
        fuzzyCompare(q.t, 0, 1e-9)
        fuzzyCompare(q.r - q.l, 0.8, 1e-9)
        compare(Crop.margins(Crop.resized(whole, -1, 0, 0.9, 0, null)).crop_left, 45)
    }
    function test_une_poignee_garde_le_format() {
        const q = Crop.resized(whole, 1, 1, -0.3, 0, 1)
        fuzzyCompare(q.r - q.l, q.b - q.t, 1e-9)
        const f = Crop.fitted(2)
        fuzzyCompare((f.r - f.l) / (f.b - f.t), 2, 1e-9)
    }
    function test_un_quart_de_tour_emporte_le_cadre() {
        const start = { angle: 0, mirror: 0, crop_left: 1, crop_top: 2, crop_right: 3, crop_bottom: 4 }
        const once = Crop.rotation(start, 90)
        verify(once.turned)
        let r = start
        for (const a of [90, 180, 270, 360])
            r = Object.assign({}, r, Crop.rotation(r, a).changes)
        compare(JSON.stringify(r), JSON.stringify(start))
        compare(Crop.flip(start).crop_left, 3)
    }
    function test_la_taille_arrondit_comme_le_moteur() {
        compare(Crop.side(1000, 10, 10), 800)
        compare(Crop.side(5, 0, 0), 16)
        compare(Crop.nearest(2.5), 2)
        compare(Crop.nearest(3.5), 4)
    }
    function test_un_cercle_revient_a_sa_place() {
        const m = [0.8, 0.1, 0.05, -0.1, 0.8, 0.12, 1.2]
        const [x, y] = Zones.toSource(m, 0.3, 0.7)
        const back = Zones.toView(m, x, y)
        fuzzyCompare(back[0], 0.3, 1e-9)
        fuzzyCompare(back[1], 0.7, 1e-9)
        compare(Zones.moved(m, [0.5, 0.5, 0.1], 9, 9)[0], 1)
        compare(Zones.resized([0, 0, 0.1], 0), [0, 0, 0.01])
        const small = Zones.touched(m, 0.3, 0.7, 0.04)
        fuzzyCompare(small[0], x, 1e-9)
        fuzzyCompare(small[1], y, 1e-9)
        verify(small[2] > 0.01 && small[2] < 0.05)
    }
    function test_le_fond_d_ecran_ne_sort_pas_de_l_image() {
        const p = Screen.part([1000, 2000], 1.5, 1)
        fuzzyCompare(p[0], 1 / 3, 1e-9)
        compare(p[1], 1)
        compare(Screen.centre(p, 0, 0), [p[0] / 2, 0.5])
    }
    function test_le_plan_suit_le_materiel() {
        const rig = { driver: "simulator", filters: ["L", "R", "G", "B"], filter: "L" }
        const plan = Plan.make(rig, "broad", 60)
        compare(plan.map(p => p.count), [15, 15, 15, 15])
        compare(Plan.seconds(plan), 3600)
        const smart = Plan.make({ driver: "alpaca", filters: ["IR", "LP"], mount: { altaz: true } }, "narrow", 30)
        compare(smart[0].filter, "LP")
        compare(smart[0].exposure, 10)
    }
}
