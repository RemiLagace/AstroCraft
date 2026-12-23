pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

ColumnLayout {
    spacing: 2

    Txt { text: Tr.t("share.formats"); kind: Txt.Muted; Layout.fillWidth: true; Layout.bottomMargin: 4 }
    Repeater {
        model: Sharing.formats
        ColumnLayout {
            id: row
            required property string modelData
            spacing: 6
            Layout.fillWidth: true

            Check {
                strong: true
                text: Tr.t("format." + row.modelData)
                help: Tr.t("format." + row.modelData + ".help")
                on: Sharing.chosen.includes(row.modelData)
                Layout.fillWidth: true
                onFlipped: on => Sharing.set(row.modelData, on)
            }
            WallpaperPanel {
                visible: row.modelData === "screen" && Sharing.framing
                Layout.fillWidth: true
                Layout.bottomMargin: 6
            }
        }
    }
}
