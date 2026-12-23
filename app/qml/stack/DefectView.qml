pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Défauts corrigés tout seuls (pixels, traces, nuages) : montrés un par un sur la photo, avec le
// choix de refuser. Les marques posées sur la photo sont fournies par l'appelant.
ColumnLayout {
    id: view
    property string topic // pixels, trails ou clouds
    property string photo // chemins d'API
    property string alt
    property size photoSize: Qt.size(3, 2)
    property string zoom
    property string zoomAlt
    property bool sideBySide: true // avant et après côte à côte, sinon l'un sous l'autre
    property int current: 0
    property int count: 0
    property string what
    property string where
    property string detail
    property string yes: Tr.t(topic + ".remove")
    property bool allowed: true // le choix général laisse décider défaut par défaut
    property bool fixed: true
    property string caption
    readonly property real ratio: layerItem.width / photoSize.width
    readonly property Item layerItem: picture.board
    default property alias marks: picture.overlay
    signal answered(bool fix)
    signal tapped(real x, real y) // en pixels de la photo

    function step(by) { current = (current + by + count) % count }

    spacing: 12

    GridLayout {
        columns: Theme.width < 760 ? 1 : 2
        columnSpacing: 18
        rowSpacing: 14
        Layout.fillWidth: true

        ZoomView {
            id: picture
            source: view.photo
            alt: view.alt
            tapZoom: false
            implicitHeight: Math.min(width * view.photoSize.height / view.photoSize.width, Theme.height * 0.7)
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignTop
            onTapped: (x, y) => view.tapped(x * view.photoSize.width, y * view.photoSize.height)
        }
        ColumnLayout {
            spacing: 8
            Layout.preferredWidth: Theme.width < 760 ? -1 : 300
            Layout.fillWidth: Theme.width < 760
            Layout.alignment: Qt.AlignTop

            RowLayout {
                spacing: 8
                Layout.fillWidth: true
                IconBtn { glyph: "left"; text: Tr.t(view.topic + ".previous"); onClicked: view.step(-1) }
                ColumnLayout {
                    spacing: 0
                    Layout.fillWidth: true
                    Txt { text: view.what; kind: Txt.H3; horizontalAlignment: Text.AlignHCenter; Layout.fillWidth: true }
                    Txt { text: view.where; kind: Txt.Small; horizontalAlignment: Text.AlignHCenter; Layout.fillWidth: true }
                }
                IconBtn { glyph: "right"; text: Tr.t(view.topic + ".next"); onClicked: view.step(1) }
            }
            Txt { visible: !view.sideBySide; text: Tr.t(view.topic + ".before"); kind: Txt.Small; Layout.fillWidth: true }
            Photo {
                source: view.zoom
                alt: view.zoomAlt
                implicitHeight: ready ? width * naturalSize.height / naturalSize.width : 150
                Layout.fillWidth: true
            }
            Txt { visible: !view.sideBySide; text: Tr.t(view.topic + ".after"); kind: Txt.Small; Layout.fillWidth: true }
            RowLayout {
                visible: view.sideBySide
                uniformCellSizes: true
                Layout.fillWidth: true
                Txt { text: Tr.t(view.topic + ".before"); kind: Txt.Small; horizontalAlignment: Text.AlignHCenter; Layout.fillWidth: true }
                Txt { text: Tr.t(view.topic + ".after"); kind: Txt.Small; horizontalAlignment: Text.AlignHCenter; Layout.fillWidth: true }
            }
            Txt { visible: text !== ""; text: view.detail; Layout.fillWidth: true }
            Txt { visible: !view.allowed; text: Tr.t(view.topic + ".alloff"); kind: Txt.Muted; Layout.fillWidth: true }
            Choice {
                visible: view.allowed
                label: Tr.t(view.topic + ".this")
                options: [{ value: true, label: view.yes }, { value: false, label: Tr.t(view.topic + ".keep") }]
                value: view.fixed
                Layout.fillWidth: true
                onChosen: value => view.answered(value)
            }
        }
    }
    Txt { visible: text !== ""; text: view.caption; kind: Txt.Muted; Layout.fillWidth: true }
}
