import QtQuick
import QtQuick.Layouts

// Tâche en cours, quand l'écran affiché ne la montre pas déjà.
RowLayout {
    id: chip
    readonly property var places: ({ scan: ["sort"], archives: ["sort"], gallery: ["sort"], build: ["stack", "develop"], export: ["share"] })
    readonly property var job: Store.job
    readonly property bool mine: job?.project === Store.projectId && (places[job?.kind] ?? []).includes(Store.step)
    readonly property bool wanted: job?.state === "running" && !mine && job.kind !== "follow" // `FollowBar` le montre partout
    readonly property string words: job ? Tr.label("job", job.kind) : ""

    spacing: 8

    Txt {
        visible: !Theme.compact && Theme.width >= 1180
        text: chip.words
        kind: Txt.Small
        wrapMode: Text.NoWrap
    }
    ProgressLine {
        implicitWidth: 56
        value: chip.job?.progress ?? 0
        label: chip.words
    }
    IconBtn {
        glyph: "close"
        text: Tr.t("common.cancel")
        onClicked: Store.cancelJob()
    }
}
