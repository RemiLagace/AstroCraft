import QtQuick
import QtQuick.Layouts

// Enregistrer, suivre l'enregistrement, ou mettre l'image à jour d'abord.
ColumnLayout {
    id: saving
    readonly property bool exporting: Store.jobRunning("export")
    readonly property bool running: exporting || Store.jobRunning("build")
    readonly property var heavy: Store.project?.heavy ?? ({ ready: true })

    spacing: 12

    function words() {
        const step = Store.job.step
        return step.code === "export.write" ? Tr.t("step.export.write", { format: Tr.label("format", step.params.format) }) : Tr.step(step)
    }

    Txt { visible: saving.running; text: visible ? saving.words() : ""; Layout.fillWidth: true }
    ProgressLine {
        visible: saving.running
        value: Store.job?.progress ?? 0
        label: Tr.t(saving.exporting ? "job.export" : "job.build")
        Layout.fillWidth: true
    }
    Btn { visible: saving.running; text: Tr.t("common.cancel"); Layout.fillWidth: true; onClicked: Store.cancelJob() }

    // L'image et sa recette doivent correspondre
    Note { visible: !saving.running && !saving.heavy.ready; text: Tr.t("share.stale"); Layout.fillWidth: true }
    Btn {
        visible: !saving.running && !saving.heavy.ready
        kind: saving.heavy.error ? "normal" : "primary"
        text: Tr.t(saving.heavy.error ? "stack.gosort" : "stack.update")
        Layout.fillWidth: true
        onClicked: saving.heavy.error ? Store.go("sort") : Store.build()
    }
    Btn {
        visible: !saving.running && saving.heavy.ready
        kind: "primary"
        text: Tr.tn("share.export", Sharing.chosen.length)
        enabled: Sharing.chosen.length > 0
        Layout.fillWidth: true
        onClicked: Sharing.save()
    }
}
