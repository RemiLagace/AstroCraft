import QtQuick
import QtQuick.Layouts

// Supprimer un projet : on dit d'abord ce qui partira, et si on pourra le reprendre.
AppDialog {
    id: dialog
    property var project
    property var contents: null
    property bool working: false
    signal removed()

    pad: 24
    title: Tr.t("project.delete.ask")
    Component.onCompleted: Net.attempt(Net.get(Store.path("/contents", project.id))).then(found => {
        if (found)
            contents = found
        else
            close()
    })

    function remove() {
        working = true
        Store.removeProject(project.id).then(done => {
            if (done) {
                Ui.toast(Tr.t("project.deleted"))
                removed()
            }
            close()
        })
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        anchors.topMargin: 4
        spacing: 14

        Txt {
            text: Tr.t(Device.hasTrash ? "project.delete.trash" : "project.delete.forever",
                       { name: dialog.project.name, size: dialog.contents ? Tr.bytes(dialog.contents.bytes) : "…" })
            Layout.fillWidth: true
        }
        Note {
            visible: (dialog.contents?.photos ?? 0) > 0
            text: Tr.tn("project.delete.photos", dialog.contents?.photos ?? 0)
            Layout.fillWidth: true
        }
        Note {
            visible: (dialog.contents?.users ?? []).length > 0
            text: Tr.t("project.delete.users", { names: Tr.list(dialog.contents?.users ?? []) })
            Layout.fillWidth: true
        }
        Txt {
            visible: (dialog.contents?.exports ?? 0) > 0
            text: Tr.tn("project.delete.exports", dialog.contents?.exports ?? 0)
            Layout.fillWidth: true
        }
        Txt { text: Tr.t("project.delete.safe"); kind: Txt.Muted; Layout.fillWidth: true }
        RowLayout {
            Layout.alignment: Qt.AlignRight
            spacing: 10
            Btn { text: Tr.t("common.cancel"); focus: true; onClicked: dialog.close() }
            Btn {
                kind: "warn"
                text: Tr.t("project.delete.do")
                enabled: dialog.contents !== null && !dialog.working
                onClicked: dialog.remove()
            }
        }
    }
}
