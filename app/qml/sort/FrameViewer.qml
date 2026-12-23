import QtQuick
import QtQuick.Layouts

// Une photo en grand, avec ses mesures. Flèches : photo voisine ; K ou G : garder ou non.
AppDialog {
    id: viewer
    property string frameId
    property var ids: []
    readonly property var frame: Sorting.byId[frameId] ?? ({ name: "", problems: [], keep: true })
    readonly property var measure: frame.measure ?? null
    readonly property bool narrow: Theme.compact && !Theme.landscape

    wide: true
    full: true
    title: frame.name
    Component.onCompleted: ids = Sorting.lights.filter(f => !Sorting.onlyAside || !f.keep).map(f => f.id)

    function step(by) { frameId = ids[(ids.indexOf(frameId) + by + ids.length) % ids.length] }

    GridLayout {
        anchors.fill: parent
        columns: viewer.narrow ? 1 : 2
        columnSpacing: 0
        rowSpacing: 0
        focus: true
        Keys.onLeftPressed: viewer.step(-1)
        Keys.onRightPressed: viewer.step(1)
        Keys.onPressed: event => {
            if (event.key === Qt.Key_K || event.key === Qt.Key_G) {
                Sorting.flip(viewer.frameId)
                event.accepted = true
            }
        }
        Component.onCompleted: forceActiveFocus()

        Rectangle {
            color: "#000000"
            Layout.fillWidth: true
            Layout.fillHeight: true

            ZoomView {
                anchors.fill: parent
                source: viewer.frameId ? Sorting.picture(viewer.frameId, 1600) : ""
                alt: viewer.frame.name
                onSourceChanged: zoom = 1
            }
            IconBtn {
                anchors { left: parent.left; verticalCenter: parent.verticalCenter; margins: 10 }
                size: 48
                glyph: "left"
                fill: Theme.glass
                text: Tr.t("common.previous")
                onClicked: viewer.step(-1)
            }
            IconBtn {
                anchors { right: parent.right; verticalCenter: parent.verticalCenter; margins: 10 }
                size: 48
                glyph: "right"
                fill: Theme.glass
                text: Tr.t("common.next")
                onClicked: viewer.step(1)
            }
        }
        ScrollPage {
            margin: 16
            Layout.fillWidth: viewer.narrow
            Layout.fillHeight: !viewer.narrow
            Layout.preferredWidth: viewer.narrow ? -1 : 300
            Layout.preferredHeight: viewer.narrow ? Math.min(contentHeight, viewer.height * 0.45) : -1

            Txt {
                text: viewer.frame.problems.length ? viewer.frame.problems.map(p => Tr.label("problem.long", p)).join(" ")
                    : Tr.t(viewer.frame.keep ? "sort.good" : "sort.byyou")
                color: viewer.frame.keep ? Theme.text : Theme.warn
                Layout.fillWidth: true
            }
            Facts {
                Layout.fillWidth: true
                lines: {
                    const f = viewer.frame, m = viewer.measure
                    return [
                        ["filter", f.filter ? Tr.filterLong(f.filter) : ""], ["exposure", f.exposure ? Tr.exposure(f.exposure) : ""],
                        ["date", f.date ? Tr.date(f.date) : ""], ["stars", m ? Tr.num(m.stars) : ""],
                        ["hfd", m?.hfd ? Tr.t("unit.px", { n: m.hfd }) : ""], ["round", m?.round ? Tr.percent(m.round) : ""],
                        ["size", f.width ? Tr.t("fact.size.value", { w: f.width, h: f.height }) : ""]
                    ].filter(x => x[1]).map(x => ({ name: Tr.t("fact." + x[0]), value: x[1] }))
                }
            }
            Btn {
                glyph: viewer.frame.keep ? "close" : "check"
                text: Tr.t(viewer.frame.keep ? "sort.setaside" : "sort.bringback")
                Layout.fillWidth: viewer.narrow
                onClicked: Sorting.flip(viewer.frameId)
            }
        }
    }
}
