import QtQuick
import QtQuick.Layouts

// Haut de l'écran Trier : résumé, sévérité, dossiers et photos de correction.
ColumnLayout {
    id: header
    property bool nothing: false
    readonly property var project: Store.project
    readonly property int light: project?.counts.light ?? 0
    signal add()

    spacing: 12

    GridLayout {
        columns: Theme.width < 640 ? 1 : 2
        columnSpacing: 24
        rowSpacing: 12
        Layout.fillWidth: true
        Layout.topMargin: Theme.compact ? 14 : 22

        ColumnLayout {
            spacing: 5
            Layout.fillWidth: true
            Txt {
                text: header.light ? Tr.tn("sort.kept", header.project.counts.kept, { total: header.light }) : Tr.t("sort.nolight")
                kind: Txt.H1
                Layout.fillWidth: true
            }
            Txt {
                visible: header.light > 0
                text: Tr.t("sort.total", { time: Tr.duration(Store.filters.reduce((s, f) => s + (f.exposure || 0), 0)) })
                kind: Txt.Muted
                Layout.fillWidth: true
            }
        }
        Btn {
            visible: header.light > 0
            kind: "primary"
            text: Tr.t("sort.next")
            glyphAfter: "right"
            enabled: header.project?.counts.kept > 0
            Layout.fillWidth: parent.columns === 1
            onClicked: Store.go("stack")
        }
    }
    WantedPanel { onAdd: header.add(); Layout.fillWidth: true }
    Flow {
        visible: header.light > 0
        spacing: Theme.compact ? 10 : 28
        Layout.fillWidth: true

        RowLayout {
            spacing: 10
            Txt { text: Tr.t("sort.picky"); kind: Txt.Muted }
            Choice {
                label: Tr.t("sort.picky")
                options: ["tolerant", "normal", "strict"].map(v => ({ value: v, label: Tr.t("picky." + v), tip: Tr.t("picky." + v + ".help") }))
                value: header.project?.picky
                onChosen: value => Sorting.setPicky(value)
            }
        }
        Choice {
            label: Tr.t("sort.show")
            options: [{ value: false, label: Tr.t("sort.show.all") }, { value: true, label: Tr.t("sort.show.aside") }]
            value: Sorting.onlyAside
            onChosen: value => Sorting.onlyAside = value
        }
    }
    Txt { // ce que fait la sévérité choisie : l'infobulle ne suffit pas au doigt
        visible: header.light > 0
        text: Tr.label("picky", (header.project?.picky ?? "normal") + ".help")
        kind: Txt.Small
        Layout.fillWidth: true
    }
    IgnoredNote { Layout.fillWidth: true }
    Sources { onAdd: header.add(); Layout.fillWidth: true }
    Txt {
        visible: header.nothing
        text: Tr.t("sort.noaside")
        kind: Txt.Muted
        Layout.topMargin: 24
    }
}
