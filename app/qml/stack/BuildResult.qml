import QtQuick
import QtQuick.Layouts

// Ce que le dernier empilement a fait.
Panel {
    id: panel
    readonly property var result: Store.lastBuild[Store.projectId] ?? null
    readonly property var lost: result?.lost ?? []

    Txt {
        text: panel.result ? Tr.tn("result.built", panel.result.built.length, { time: Tr.duration(panel.result.seconds) }) : ""
        kind: Txt.H3
        Layout.fillWidth: true
    }
    Txt {
        visible: (panel.result?.reused ?? []).length > 0
        text: Tr.t("result.reused", { filters: Tr.list(panel.result?.reused ?? []) })
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    Note { visible: panel.lost.length > 0; text: Tr.tn("result.lost", panel.lost.length); Layout.fillWidth: true }
    Txt {
        visible: panel.lost.length > 0
        text: panel.lost.join("\n")
        kind: Txt.Muted
        wrapMode: Text.WrapAnywhere
        Layout.fillWidth: true
    }
}
