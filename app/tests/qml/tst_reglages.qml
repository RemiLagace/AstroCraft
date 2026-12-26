import QtQuick
import AstroCraft

// Réglages : la langue se choisit dans une liste déroulante, qui montre celle de l'écran.
Item {
    id: place
    width: 600
    height: 900

    Component { id: settings; SettingsDialog { } }

    Project {
        name: "Reglages"
        when: windowShown

        function cleanupTestCase() { Texts.choose("") }
        function lists(item) {
            const own = item instanceof Select && item.label === Tr.t("settings.language") ? [item] : []
            return Array.from(item.children ?? []).reduce((all, c) => all.concat(lists(c)), own)
        }
        function test_langue() {
            Texts.choose("fr")
            const dialog = settings.createObject(place)
            dialog.open()
            tryVerify(() => lists(dialog.contentItem).length === 1)
            const list = lists(dialog.contentItem)[0]
            compare(list.count, Texts.languages.length)
            compare(list.displayText, "Français")

            list.activated(Texts.languages.findIndex(l => l.code === "en"))
            compare(Tr.language, "en")
            compare(list.displayText, "English")
            tryVerify(() => requests("settings").some(r => r.method === "PUT" && r.body.language === "en"))
            dialog.close()
        }
    }
}
