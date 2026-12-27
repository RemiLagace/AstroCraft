pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Réglages de l'étape choisie.
ColumnLayout {
    id: panel
    property bool titled: false
    readonly property string node: Dev.node
    readonly property var step: Recipe.stepOf(node)

    spacing: 14

    Txt { visible: panel.titled; text: Dev.title(panel.node); kind: Txt.H2; Layout.fillWidth: true }
    Txt {
        visible: panel.node !== "styles"
        text: panel.node === "styles" ? "" : Tr.t("node." + panel.node + ".help")
        kind: Txt.Muted
        Layout.topMargin: panel.titled ? -8 : 0
        Layout.fillWidth: true
    }
    RowLayout {
        visible: panel.step !== undefined && Recipe.isOff(panel.node)
        spacing: 10
        Layout.fillWidth: true
        Note { text: Tr.t("develop.skipped"); Layout.fillWidth: true }
        LinkBtn { text: Tr.t("develop.turnon"); onClicked: Recipe.flip(panel.node) }
    }
    Loader {
        Layout.fillWidth: true
        sourceComponent: panel.node === "styles" ? styles : ["photos", "stack", "starless"].includes(panel.node) ? facts
            : panel.node === "optics" ? optics : panel.node === "palette" ? palettes : panel.node === "crop" ? crop : params
    }

    Component { id: styles; StyleList { } }
    Component { id: palettes; PalettePanel { } }
    Component { id: crop; CropPanel { } }
    Component { id: params; ParamPanel { } }
    Component {
        id: facts
        ColumnLayout {
            spacing: 14
            Facts {
                lines: Store.filters.filter(f => f.kept).map(f => ({
                    name: Tr.filterLong(f.filter), value: Tr.tn("count.photos", f.kept) + " · " + Tr.duration(f.exposure)
                }))
                Layout.fillWidth: true
            }
            ViewSwitch {
                visible: panel.node === "starless"
                text: Tr.t("develop.mask")
                help: Tr.t("develop.mask.help")
                on: Dev.mask
                Layout.fillWidth: true
                onFlipped: Dev.lookMask(!Dev.mask)
            }
            CirclesPanel {
                visible: panel.node === "starless"
                title: Tr.t("develop.keep")
                help: Tr.t("develop.keep.help")
                add: Tr.t("develop.keep.add")
                Layout.fillWidth: true
            }
            Btn {
                readonly property string where: panel.node === "photos" ? "sort" : "stack"
                text: Tr.t(where === "sort" ? "develop.gosort" : "develop.gostack2")
                onClicked: Store.go(where)
            }
        }
    }
    Component {
        id: optics
        ColumnLayout {
            spacing: 14
            ParamSlider { name: "optics"; limits: [0, 100, 50]; Layout.fillWidth: true }
            Note { glyph: "loupe"; text: Tr.t("develop.optics.hint"); Layout.fillWidth: true }
            LinkBtn { text: Tr.t("develop.optics.loupe"); onClicked: Dev.openLoupe(0.5, 0.5) }
        }
    }
}
