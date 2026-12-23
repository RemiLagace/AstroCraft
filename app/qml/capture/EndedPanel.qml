import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: panel
    readonly property var session: Scope.session
    spacing: 16

    Txt { text: Tr.t(panel.session?.state === "error" ? "session.error" : "session.ended"); kind: Txt.H1; Layout.fillWidth: true }
    Note {
        visible: Boolean(panel.session?.error)
        text: panel.session?.error ? Net.errorText(panel.session.error) : ""
        Layout.fillWidth: true
    }
    Txt { text: Tr.tn("session.frames", panel.session?.frames ?? 0); Layout.fillWidth: true }
    Btn {
        visible: (panel.session?.frames ?? 0) > 0
        kind: "primary"
        text: Tr.t("session.sort")
        Layout.fillWidth: true
        onClicked: Scope.collect()
    }
    LinkBtn {
        text: Tr.t("session.again")
        onClicked: Scope.stage = "target"
    }
}
