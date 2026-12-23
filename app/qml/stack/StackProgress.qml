import QtQuick
import QtQuick.Layouts

// Avancement de l'empilement.
ColumnLayout {
    id: progress
    readonly property string words: Store.job ? Tr.step(Store.job.step) : ""
    property real now: Date.now()

    spacing: 12
    onWordsChanged: if (visible) Ui.announce(words)

    Timer { running: progress.visible; interval: 1000; repeat: true; triggeredOnStart: true; onTriggered: progress.now = Date.now() }
    Txt { text: progress.words; font.pixelSize: 17; Layout.fillWidth: true }
    ProgressLine { value: Store.job?.progress ?? 0; label: Tr.t("job.build"); Layout.fillWidth: true }
    RowLayout {
        Layout.fillWidth: true
        Txt {
            text: Store.buildStarted ? Tr.t("stack.elapsed", { time: Tr.duration(Math.max(0, progress.now - Store.buildStarted) / 1000) }) : ""
            kind: Txt.Muted
            Layout.fillWidth: true
        }
        Btn { text: Tr.t("common.cancel"); onClicked: Store.cancelJob() }
    }
}
