pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Choisir une cible : les meilleures de la nuit d'abord.
ColumnLayout {
    id: stage
    readonly property string query: plain(Scope.search)
    readonly property var found: (Scope.targets ?? []).filter(x => !query || plain([x.id, x.name?.fr, x.name?.en].join(" ")).includes(query))
    readonly property var up: found.filter(x => x.visible !== false) // null : lieu inconnu, on ne cache rien
    readonly property var down: found.filter(x => x.visible === false)

    function plain(s) {
        return s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/œ/gi, "oe").toLowerCase().replace(/\s/g, "")
    }

    spacing: 10
    Component.onCompleted: Scope.loadTargets()

    Txt { text: Tr.t("target.help"); kind: Txt.Muted; Layout.fillWidth: true }
    Input {
        text: Scope.search
        placeholderText: Tr.t("target.search")
        inputMethodHints: Qt.ImhNoPredictiveText
        Layout.fillWidth: true
        onTextEdited: Scope.search = text
    }
    ColumnLayout {
        spacing: 2
        Layout.fillWidth: true

        Repeater {
            model: stage.up
            TargetRow { Layout.fillWidth: true }
        }
    }
    Txt {
        visible: Scope.targets !== null && !stage.up.length
        text: Tr.t("target.none")
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    Disclosure {
        visible: stage.down.length > 0
        title: Tr.tn("target.hidden", stage.down.length)
        opened: stage.query !== "" && !stage.up.length
        Layout.fillWidth: true

        ColumnLayout {
            spacing: 2
            Layout.fillWidth: true
            Repeater {
                model: stage.down
                TargetRow { Layout.fillWidth: true }
            }
        }
    }
}
