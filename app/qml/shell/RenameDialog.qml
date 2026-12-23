import QtQuick
import QtQuick.Layouts

AppDialog {
    id: dialog
    pad: 24
    title: Tr.t("project.name")

    function save() {
        const name = field.text.trim()
        if (name)
            Net.attempt(Store.patchProject({ name: name }))
        close()
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        anchors.topMargin: 4
        spacing: 16

        Input {
            id: field
            text: Store.project?.name ?? ""
            label: Tr.t("project.name")
            maximumLength: 80
            focus: true
            Layout.fillWidth: true
            onAccepted: dialog.save()
            Component.onCompleted: {
                forceActiveFocus()
                selectAll()
            }
        }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 10
            Btn { text: Tr.t("common.cancel"); onClicked: dialog.close() }
            Btn { kind: "primary"; text: Tr.first(["common.save", "common.continue"]); onClicked: dialog.save() }
        }
    }
}
