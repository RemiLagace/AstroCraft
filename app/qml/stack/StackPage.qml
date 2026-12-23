pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Empiler : ce qui sera calculé, ce qui est déjà prêt, et l'avancement en mots simples.
Loader {
    id: page
    sourceComponent: Store.project?.counts.light ? work : nothing

    Component {
        id: nothing
        Empty {
            title: Tr.t("stack.title")
            text: Tr.t("stack.nophotos")
            Btn {
                kind: "primary"
                text: Tr.t("stack.nophotos.go")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("sort")
            }
        }
    }
    Component {
        id: work
        ScrollPage {
            id: view
            readonly property bool running: Store.jobRunning("build")
            readonly property var heavy: Store.project?.heavy ?? ({ ready: false, filters: [], error: null })
            readonly property bool fine: !running && !heavy.error

            maxWidth: 940
            spacing: 14

            StackHead { running: view.running; Layout.fillWidth: true }
            StackProgress { visible: view.running; Layout.fillWidth: true }
            Lanes { Layout.fillWidth: true }

            BuildResult { visible: !view.running && view.heavy.ready && result !== null; Layout.fillWidth: true }
            TroublePanel { visible: !view.running && Boolean(view.heavy.error); Layout.fillWidth: true }
            Note { // le ciel n'a pas été reconnu : les étoiles sont parties d'après leur forme
                visible: view.fine && view.heavy.ready && Store.built.some(b => b.stars === "unsolved")
                text: Tr.t("catalogue.unsolved")
                Layout.fillWidth: true
            }
            MapsPanel {
                visible: view.fine && view.heavy.ready && maps.length > 0
                topic: "calibration"
                help: Tr.t("calibration.auto.help")
                maps: view.heavy.filters.filter(f => f.calibration.state === "auto").map(f => ({ filter: f.filter, text: "" }))
                Layout.fillWidth: true
            }
            MapsPanel {
                visible: view.fine && view.heavy.ready && maps.length > 0
                topic: "coverage"
                help: Tr.t("coverage.help")
                maps: Store.built.some(b => b.coverage == null) ? [] : Store.built.map(b => ({
                    filter: b.filter, text: Tr.t("coverage.mean", { part: Tr.percent(b.coverage) })
                }))
                Layout.fillWidth: true
            }
            TrailsPanel { visible: view.fine && Store.built.length > 0; Layout.fillWidth: true }
            CloudsPanel { visible: view.fine && Store.built.length > 0; Layout.fillWidth: true }
            PixelsPanel { visible: view.fine; Layout.fillWidth: true }
            Disclosure {
                visible: !view.running
                title: Tr.t("common.advanced")
                Layout.fillWidth: true
                StackSettings { Layout.fillWidth: true; Layout.maximumWidth: 560 }
            }
        }
    }
}
