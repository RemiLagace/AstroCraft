pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Capturer : brancher, choisir une cible, pointer, faire la mise au point, photographier.
Loader {
    id: page
    sourceComponent: Scope.connected ? scopeView : connectView

    Component.onCompleted: {
        // Fin d'une séance dont les photos n'ont pas encore été triées
        if (Scope.session && !Scope.running && Local.session !== "")
            Scope.stage = "ended"
        Scope.poll()
    }

    Component { id: connectView; ConnectPage { } }
    Component {
        id: scopeView
        GridLayout {
            columns: Theme.compact && !Theme.landscape ? 1 : 2
            rowSpacing: 0
            columnSpacing: 0

            ColumnLayout {
                spacing: 0
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.maximumHeight: parent.columns === 1 ? page.height * 0.42 : -1

                ScopePhoto {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                }
                RigStatus {
                    Layout.fillWidth: true
                    Layout.margins: Theme.compact ? 10 : 16
                }
                RigDetails {
                    visible: !Theme.compact
                    Layout.fillWidth: true
                    Layout.leftMargin: 16
                    Layout.rightMargin: 16
                    Layout.bottomMargin: 10
                }
            }
            Guide {
                Layout.fillHeight: true
                Layout.fillWidth: parent.columns === 1
                Layout.preferredWidth: parent.columns === 1 ? -1 : Theme.compact ? 380 : 420
            }
        }
    }
}
