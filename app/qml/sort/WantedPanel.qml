import QtQuick
import QtQuick.Layouts

// Recette importée : quelles photos brutes il manque encore.
ColumnLayout {
    id: panel
    readonly property var wanted: Store.project?.wanted ?? null
    readonly property bool complete: wanted !== null && wanted.found >= wanted.total
    signal add()
    visible: wanted !== null

    Note {
        visible: panel.complete
        glyph: "check"
        text: panel.wanted ? Tr.tn("wanted.complete", panel.wanted.total) : ""
        Layout.fillWidth: true
    }
    Panel {
        visible: panel.wanted !== null && !panel.complete
        Layout.fillWidth: true

        Txt {
            text: !panel.wanted ? "" : panel.wanted.found ? Tr.t("wanted.partial", { found: panel.wanted.found, total: panel.wanted.total })
                : Tr.tn("wanted.none", panel.wanted.total)
            kind: Txt.H2
            Layout.fillWidth: true
        }
        Txt { text: Tr.t("wanted.help"); Layout.fillWidth: true }
        Btn {
            kind: panel.wanted?.found ? "normal" : "primary"
            glyph: "folder"
            text: Tr.t("wanted.choose")
            Layout.maximumWidth: parent.width
            onClicked: panel.add()
        }
        Disclosure {
            title: Tr.tn("wanted.missing", panel.wanted?.missing.length ?? 0)
            opened: panel.wanted !== null && !panel.wanted.found && panel.wanted.missing.length < 6
            Layout.fillWidth: true
            Txt {
                text: (panel.wanted?.missing ?? []).slice(0, 200).join("\n")
                    + (panel.wanted?.missing.length > 200 ? "\n" + Tr.t("wanted.more", { n: panel.wanted.missing.length - 200 }) : "")
                kind: Txt.Muted
                wrapMode: Text.WrapAnywhere
                Layout.fillWidth: true
            }
        }
    }
}
