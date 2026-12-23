pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Une image du moteur par filtre : avant et après correction, ou nombre de poses par pixel.
Panel {
    id: panel
    property string topic // calibration ou coverage
    property string help
    property var maps: [] // [{filter, text}]
    readonly property string stamp: String(Date.now())

    Txt { text: panel.help; Layout.fillWidth: true }
    Disclosure {
        id: fold
        title: Tr.t(panel.topic + ".show")
        Layout.fillWidth: true

        GridLayout {
            columns: panel.topic === "calibration" ? 1 : Math.max(1, Math.floor(panel.width / 280))
            columnSpacing: 14
            rowSpacing: 14
            Layout.fillWidth: true

            Repeater {
                model: fold.everOpened ? panel.maps : []
                ColumnLayout {
                    id: map
                    required property var modelData
                    spacing: 6
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignTop
                    Photo {
                        id: photo
                        source: Store.path("/" + panel.topic + "/" + encodeURIComponent(map.modelData.filter) + "?v=" + panel.stamp)
                        alt: Tr.t(panel.topic + ".alt", { filter: Tr.filterLong(map.modelData.filter) })
                        implicitHeight: ready ? width * naturalSize.height / naturalSize.width : 160
                        Layout.fillWidth: true
                    }
                    Txt {
                        text: [Tr.filterLong(map.modelData.filter), map.modelData.text].filter(Boolean).join(" · ")
                        font.pixelSize: 14
                        Layout.fillWidth: true
                    }
                }
            }
        }
        Txt { text: Tr.t(panel.topic + ".legend"); kind: Txt.Muted; Layout.fillWidth: true }
    }
}
