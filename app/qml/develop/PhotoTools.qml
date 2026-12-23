import QtQuick
import QtQuick.Layouts

// Annuler, rétablir, comparer (maintenu) et loupe.
Rectangle {
    id: tools
    implicitWidth: row.implicitWidth + 10
    implicitHeight: row.implicitHeight + 8
    radius: 10
    color: Theme.glass

    RowLayout {
        id: row
        anchors.centerIn: parent
        spacing: 4

        IconBtn { glyph: "undo"; text: Tr.t("develop.undo"); enabled: Recipe.canUndo; onClicked: Recipe.undo() }
        IconBtn { glyph: "redo"; text: Tr.t("develop.redo"); enabled: Recipe.canRedo; onClicked: Recipe.redo() }
        Btn {
            kind: "plain"
            small: true
            glyph: "compare"
            text: Tr.t("develop.compare")
            tip: Tr.t("develop.compare.help")
            on: down
            onDownChanged: Dev.compare(down)
        }
        Btn {
            kind: "plain"
            small: true
            glyph: "loupe"
            text: Theme.compact && Theme.width < 380 ? "" : Tr.t("develop.loupe")
            tip: Tr.t("develop.loupe.help")
            on: Dev.loupe !== null && !Dev.cropping
            enabled: !Dev.cropping
            onClicked: Dev.loupe ? Dev.loupe = null : Dev.openLoupe(0.5, 0.5)
        }
    }
}
