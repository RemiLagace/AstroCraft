import QtTest
import AstroCraft

// Version affichée au bas de l'accueil.
TestCase {
    name: "Accueil"

    function init() { Texts.choose("fr") }
    function cleanup() {
        Store.info = null
        Texts.choose("")
    }

    function test_version_et_commit() {
        Store.info = { version: "1.2.0", commit: "1234567" } // que des chiffres : pas un nombre à mettre en forme
        compare(Store.version, "AstroCraft 1.2.0, commit 1234567")
    }
    function test_commit_inconnu() {
        Store.info = { version: "1.2.0", commit: null }
        compare(Store.version, "AstroCraft 1.2.0")
    }
    function test_rien_avant_la_reponse_du_moteur() {
        Store.info = null
        compare(Store.version, "")
    }
}
