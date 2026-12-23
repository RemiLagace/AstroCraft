pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Colonne qui guide pas à pas. L'action du moment reste en bas, toujours visible.
Rectangle {
    id: guide
    readonly property bool placed: Store.settings.latitude != null && Store.settings.longitude != null
    readonly property string mode: Scope.running ? "session" : Scope.session && Scope.stage === "ended" ? "ended" : placed ? "stages" : "place"

    color: Theme.panel
    onModeChanged: if (mode === "stages" && Scope.stage === "ended") Scope.stage = "target"

    Rectangle { width: Theme.compact && !Theme.landscape ? parent.width : 1; height: Theme.compact && !Theme.landscape ? 1 : parent.height; color: Theme.line }

    ColumnLayout {
        anchors { fill: parent; leftMargin: 1; topMargin: 1 }
        spacing: 0

        ScrollPage {
            id: scroll
            margin: Theme.compact ? 14 : 20
            spacing: 14
            Layout.fillWidth: true
            Layout.fillHeight: true

            Loader {
                visible: guide.mode !== "stages"
                active: visible
                Layout.fillWidth: true
                sourceComponent: guide.mode === "session" ? session : guide.mode === "ended" ? ended : place
            }
            Repeater {
                model: guide.mode === "stages" ? ["target", "focus", "shoot"] : []

                Stage {
                    required property string modelData
                    required property int index
                    name: modelData
                    number: index + 1
                    Layout.fillWidth: true
                }
            }
            RigDetails {
                visible: Theme.compact
                Layout.fillWidth: true
            }
        }
        StageAction {
            visible: guide.mode === "stages"
            Layout.fillWidth: true
            Layout.margins: Theme.compact ? 10 : 16
        }
    }
    Component { id: session; SessionPanel { } }
    Component { id: ended; EndedPanel { } }
    Component {
        id: place
        ColumnLayout {
            spacing: 14
            Txt { text: Tr.t("location.title"); kind: Txt.H1; Layout.fillWidth: true }
            PlaceForm { Layout.fillWidth: true }
        }
    }
}
