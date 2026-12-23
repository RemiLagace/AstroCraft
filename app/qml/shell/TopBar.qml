import QtQuick
import QtQuick.Layouts

Rectangle {
    id: bar
    property real safeTop: 0
    readonly property bool inProject: Store.hasProject && Store.step !== "home"

    implicitHeight: 56 + safeTop
    color: Theme.panel

    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.line }

    RowLayout {
        anchors { fill: parent; topMargin: bar.safeTop; leftMargin: 8; rightMargin: 8 }
        spacing: Theme.compact ? 2 : 8

        RowLayout {
            spacing: 2
            Layout.fillWidth: true
            Layout.preferredWidth: 1

            Brand { wordless: Theme.compact || Theme.width < 1180 }
            ProjectName {
                visible: bar.inProject
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth
            }
            Item { Layout.fillWidth: true; Layout.minimumWidth: 0 }
        }
        StepBar {
            visible: !Theme.compact
            above: true
            Layout.fillHeight: true
        }
        RowLayout {
            spacing: 4
            Layout.fillWidth: !Theme.compact
            Layout.preferredWidth: Theme.compact ? -1 : 1

            Item { Layout.fillWidth: true }
            JobChip { visible: wanted }
            StopBtn { short: Theme.compact }
            NightBtn { }
            IconBtn {
                glyph: "gear"
                text: Tr.first(["settings.title", "settings.language"])
                onClicked: Ui.open(settings)
            }
        }
    }
    Component { id: settings; SettingsDialog { } }
}
