pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Embellir : l'image en grand, la chaîne des étapes, et les réglages de l'étape choisie.
Loader {
    id: page
    sourceComponent: !Store.built.length ? nothing : !Theme.compact ? desk : Theme.landscape ? lying : standing

    Component.onCompleted: if (Store.built.length) Dev.enter(Theme.compact)
    Component.onDestruction: {
        Dev.active = false
        Dev.comparing = false
        Recipe.flush()
    }
    Connections {
        target: Store
        function onJobDone(job) {
            if (job.project !== Store.projectId || !Store.restacked(job))
                return
            Recipe.load()
            Dev.enter(Theme.compact)
        }
    }
    Shortcut { sequences: [StandardKey.Undo]; onActivated: Recipe.undo() }
    Shortcut { sequences: ["Ctrl+Shift+Z", "Ctrl+Y"]; onActivated: Recipe.redo() }
    Shortcut { sequence: "Escape"; enabled: Dev.loupe !== null; onActivated: Dev.loupe = null }

    Component {
        id: nothing
        Empty {
            title: Tr.t("develop.title")
            text: Tr.t("develop.notstacked")
            Btn {
                kind: "primary"
                text: Tr.t("develop.gostack")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("stack")
            }
        }
    }
    Component { // ordinateur : réglages à côté, chaîne en bas
        id: desk
        ColumnLayout {
            spacing: 0
            RowLayout {
                spacing: 0
                PhotoStage { Layout.fillWidth: true; Layout.fillHeight: true }
                SidePanel { Layout.fillHeight: true; Layout.preferredWidth: 340 }
            }
            StaleBar { Layout.fillWidth: true }
            Chain { Layout.fillWidth: true }
        }
    }
    Component { // téléphone debout : l'image, puis le tiroir des réglages et les étapes sous le pouce
        id: standing
        ColumnLayout {
            spacing: 0
            StaleBar { Layout.fillWidth: true }
            PhotoStage { Layout.fillWidth: true; Layout.fillHeight: true }
            StepSheet { available: page.height; Layout.fillWidth: true }
            ChainStrip { Layout.fillWidth: true }
        }
    }
    Component { // téléphone couché : les réglages à droite
        id: lying
        RowLayout {
            spacing: 0
            ColumnLayout {
                spacing: 0
                StaleBar { Layout.fillWidth: true }
                PhotoStage { Layout.fillWidth: true; Layout.fillHeight: true }
                ChainStrip { flat: true; Layout.fillWidth: true }
            }
            StepSheet { sideways: true; available: page.width; Layout.fillHeight: true }
        }
    }
}
