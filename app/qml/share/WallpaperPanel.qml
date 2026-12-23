pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../logic/wallpaper.js" as Frame

// Écran visé et agrandissement.
Rectangle {
    id: panel
    implicitHeight: column.implicitHeight + 24
    radius: Theme.radius
    color: "transparent"
    border.color: Theme.line

    ColumnLayout {
        id: column
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
        spacing: 10

        Select {
            label: Tr.t("format.screen")
            options: Object.entries(Frame.SCREENS).map(e => ({
                value: e[0], label: e[1] ? Tr.t("screen." + e[0]) + " – " + Tr.num(e[1][0]) + " × " + Tr.num(e[1][1]) : Tr.t("screen." + e[0])
            }))
            choice: Wallpaper.screen
            Layout.fillWidth: true
            onChosen: value => Wallpaper.screen = value
        }
        RowLayout {
            visible: Wallpaper.screen === "custom"
            spacing: 8
            NumberInput { label: Tr.t("screen.width"); value: Wallpaper.custom[0]; Layout.preferredWidth: 90; onEntered: v => Wallpaper.setSide(0, v) }
            Txt { text: "×" }
            NumberInput { label: Tr.t("screen.height"); value: Wallpaper.custom[1]; Layout.preferredWidth: 90; onEntered: v => Wallpaper.setSide(1, v) }
            Txt { text: Tr.t("screen.pixels"); kind: Txt.Muted }
        }
        RowLayout {
            spacing: 12
            Layout.fillWidth: true
            Txt { text: Tr.t("screen.zoom"); font.pixelSize: 14 }
            Range {
                label: Tr.t("screen.zoom")
                from: 1
                to: 5
                stepSize: 0.05
                value: Wallpaper.zoom
                Layout.fillWidth: true
                onMoved: Wallpaper.zoom = value
            }
        }
        Txt {
            text: Tr.t(Wallpaper.blurry ? "screen.small" : Wallpaper.screen === "iphone" ? "screen.iphone.help" : "screen.drag")
            kind: Txt.Muted
            Layout.fillWidth: true
        }
    }
}
