import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: form
    property string host
    property int port
    property bool main: false // l'action principale de l'écran
    property bool busy: false
    signal chosen(string host, int port)

    spacing: 14

    RowLayout {
        spacing: 12
        Layout.fillWidth: true

        Labelled {
            text: Tr.t("connect.host")
            Layout.fillWidth: true
            Layout.preferredWidth: 3
            Input {
                id: hostField
                label: Tr.t("connect.host")
                text: form.host
                inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase
                Layout.fillWidth: true
            }
        }
        Labelled {
            text: Tr.t("connect.port")
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            NumberInput {
                id: portField
                label: Tr.t("connect.port")
                value: form.port
                Layout.fillWidth: true
            }
        }
    }
    Btn {
        kind: form.main ? "primary" : "normal"
        text: Tr.t("connect.go")
        enabled: !form.busy && hostField.text.trim() !== "" && portField.parsed >= 1 && portField.parsed <= 65535
        Layout.fillWidth: true
        onClicked: form.chosen(hostField.text.trim(), portField.parsed)
    }
}
