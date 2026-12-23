import QtQuick
import QtQuick.Layouts

// Encadré replié qui demande les défauts au moteur à la première ouverture. `data_` : sa réponse.
Panel {
    id: panel
    property string topic
    property var data_: null
    property bool failed: false
    property bool none: false
    default property alias body: inner.data

    // Un nouvel empilement ou une photo de moins : la liste n'est plus la bonne
    readonly property string key: [Store.projectId, Store.project?.heavy.reference, Store.project?.counts.light, Store.project?.counts.dark,
        JSON.stringify(Store.built), topic === "pixels" || Store.project?.heavy.ready].join(" ")
    onKeyChanged: {
        if (topic !== "pixels" && !Store.project?.heavy.ready)
            return
        data_ = null
        if (fold.opened)
            load()
    }

    function load() {
        if (data_)
            return
        failed = false
        Net.attempt(Net.get(Store.path("/" + topic))).then(found => {
            data_ = found ?? null
            failed = !found
        })
    }
    /// Enregistre un choix ; les étapes lourdes seront alors à refaire.
    function save(choice) {
        const changes = {}
        changes[topic] = choice
        Net.attempt(Store.patchProject(changes))
    }

    Txt { text: Tr.t(panel.topic + ".help"); Layout.fillWidth: true }
    Disclosure {
        id: fold
        title: Tr.t(panel.topic + ".show")
        Layout.fillWidth: true
        onOpenedChanged: if (opened) panel.load()

        Txt {
            visible: panel.topic === "pixels" && (panel.failed || panel.data_ === null)
            text: Tr.t(panel.failed ? "pixels.unavailable" : "pixels.searching")
            kind: Txt.Muted
            Layout.fillWidth: true
        }
        Note { visible: panel.data_ !== null && panel.none; glyph: "check"; text: Tr.t(panel.topic + ".none"); Layout.fillWidth: true }
        ColumnLayout {
            id: inner
            visible: panel.data_ !== null && !panel.none
            spacing: 16
            Layout.fillWidth: true
        }
    }
}
