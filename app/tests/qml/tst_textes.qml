import QtTest
import AstroCraft

// Mêmes phrases et mêmes nombres que l'interface web. Valeurs attendues : Intl, dans Node.
TestCase {
    name: "Textes"

    function init() { Texts.choose("fr") }
    function cleanupTestCase() { Texts.choose("") }

    function test_les_langues_viennent_des_fichiers() {
        const codes = Texts.languages.map(l => l.code)
        verify(codes.includes("fr") && codes.includes("en"))
    }
    function test_changer_de_langue_remet_les_phrases_a_jour() {
        compare(label.text, "Capturer")
        Texts.choose("en")
        compare(label.text, "Capture")
    }
    function test_langue_du_depart_data() {
        return [
            { tag: "français du Québec", wanted: "", system: ["fr-CA", "fr", "en-CA"], found: "fr" },
            { tag: "anglais", wanted: "", system: ["en-GB", "fr"], found: "en" },
            { tag: "écriture précisée", wanted: "", system: ["fr-Latn-CA"], found: "fr" },
            { tag: "langue absente", wanted: "", system: ["de-DE"], found: "en" },
            { tag: "langue absente, français ensuite", wanted: "", system: ["de-DE", "fr-FR"], found: "en" },
            { tag: "système muet", wanted: "", system: [], found: "en" },
            { tag: "choix de l'utilisateur", wanted: "fr", system: ["en-US"], found: "fr" },
            { tag: "choix qui n'existe plus", wanted: "xx", system: ["fr-CA"], found: "fr" }
        ]
    }
    function test_langue_du_depart(data) { compare(Texts.closest(data.wanted, data.system), data.found) }
    function test_les_parametres_sont_remplaces() {
        verify(Tr.t("target.point", { inconnu: 1 }).endsWith("{name}"))
        verify(Tr.t("focus.size", { n: 2.25 }).endsWith("2,3\u00a0px"))
        verify(Tr.t("target.point", { name: "{n} 100 %" }).endsWith("{n} 100 %"))
    }
    function test_un_texte_absent_montre_sa_cle() {
        ignoreWarning("missing translation: rien.du.tout")
        compare(Tr.t("rien.du.tout"), "rien.du.tout")
        verify(!Tr.has("rien.du.tout"))
        compare(Tr.first(["rien.du.tout", "common.close"]), "Fermer")
        compare(Tr.label("filter", "Zeta"), "Zeta")
    }
    function test_pluriels_data() {
        return [
            { tag: "fr 0", language: "fr", n: 0, text: "0 photo enregistrée." },
            { tag: "fr 1", language: "fr", n: 1, text: "1 photo enregistrée." },
            { tag: "fr 2", language: "fr", n: 2, text: "2 photos enregistrées." },
            { tag: "fr 1200", language: "fr", n: 1200, text: "1\u202f200 photos enregistrées." },
            { tag: "en 0", language: "en", n: 0, text: "0 photos saved." },
            { tag: "en 1", language: "en", n: 1, text: "1 photo saved." },
            { tag: "en 1200", language: "en", n: 1200, text: "1,200 photos saved." }
        ]
    }
    function test_pluriels(data) {
        Texts.choose(data.language)
        compare(Tr.tn("session.frames", data.n), data.text)
    }
    function test_nombres_data() {
        return [
            { tag: "groupes", value: 1234567, digits: 0, fr: "1\u202f234\u202f567", en: "1,234,567" },
            { tag: "décimale", value: 1234.5, digits: 1, fr: "1\u202f234,5", en: "1,234.5" },
            { tag: "zéro inutile", value: 3, digits: 2, fr: "3", en: "3" },
            { tag: "demie", value: 2.5, digits: 0, fr: "3", en: "3" },
            { tag: "2,25", value: 2.25, digits: 1, fr: "2,3", en: "2.3" },
            { tag: "1,005", value: 1.005, digits: 2, fr: "1,01", en: "1.01" },
            { tag: "négatif", value: -12.34, digits: 1, fr: "-12,3", en: "-12.3" },
            { tag: "presque zéro", value: -0.4, digits: 0, fr: "0", en: "0" }
        ]
    }
    function test_nombres(data) {
        compare(Tr.num(data.value, data.digits), data.fr)
        Texts.choose("en")
        compare(Tr.num(data.value, data.digits), data.en)
    }
    function test_unites() {
        compare(Tr.duration(45), "45\u202fs")
        compare(Tr.duration(1800), "30\u00a0min")
        compare(Tr.duration(5400), "1\u202fh 30\u00a0min")
        compare(Tr.exposure(0.25), "0,25\u202fs")
        compare(Tr.bytes(314000), "314\u202fko")
        compare(Tr.bytes(1.25e9), "1,3\u202fGo")
        compare(Tr.percent(0.456), "46\u00a0%")
        compare(Tr.signed(12), "+12")
        compare(Tr.signed(-12), "−12")
        Texts.choose("en")
        compare(Tr.duration(5400), "1 hr 30 min")
        compare(Tr.duration(45), "45 sec")
        compare(Tr.bytes(5.2e6), "5.2 MB")
        compare(Tr.percent(0.456), "46%")
    }
    function test_listes() {
        compare(Tr.list(["a"]), "a")
        compare(Tr.list(["a", "b", "c"]), "a, b et c")
        Texts.choose("en")
        compare(Tr.list(["a", "b", "c"]), "a, b, and c")
    }
    function test_dates() {
        const when = new Date(2024, 1, 5, 21, 4).getTime() / 1000
        compare(Tr.date(when), "5 févr. 2024, 21:04")
        compare(Tr.date(when, false), "5 février 2024")
        Texts.choose("en")
        compare(Tr.date(when).replace("\u202f", " "), "Feb 5, 2024, 9:04 PM")
        compare(Tr.date(when, false), "February 5, 2024")
    }

    Txt { id: label; text: Tr.t("nav.capture") }
}
