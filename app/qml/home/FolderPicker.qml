pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Choix d'un dossier de photos, avec les raccourcis et le nombre de FITS donnés par le moteur.
AppDialog {
    id: picker
    property var done: null
    property var here: null
    property string problem: ""
    property bool checking: false
    readonly property bool ios: Qt.platform.os === "ios"

    wide: true
    title: Tr.t("browse.title")

    function read(path) { return Net.get("browse?path=" + encodeURIComponent(path ?? "")) }
    function visit(path, trouble) {
        read(path).then(next => {
            here = next
            problem = trouble ?? ""
            folders.positionViewAtBeginning()
        }).catch(e => {
            problem = Net.errorText(e)
            // Le dernier dossier choisi était sur une clé retirée : le dire, et montrer autre chose
            if (!here && path)
                visit("", problem)
        })
    }
    /// De retour du gestionnaire de fichiers : la clé ouverte ou retirée là-bas se voit sans rien cliquer.
    function again() {
        if (!here?.mount_first)
            return
        const path = here.path
        read(path).then(next => {
            if (here.path === path)
                here = Object.assign({}, here, { shortcuts: next.shortcuts, mount_first: next.mount_first })
        }).catch(e => visit("", Net.errorText(e)))
    }
    /// Le dossier affiché a pu disparaître : le savoir avant de fermer et de créer un projet.
    function pick() {
        const path = here.path
        checking = true
        read(path).then(() => {
            checking = false
            if (!opened || here.path !== path)
                return
            Local.folder = path
            close()
            done(path)
        }).catch(e => {
            checking = false
            visit("", Net.errorText(e))
        })
    }
    Component.onCompleted: visit(Local.folder)
    Connections {
        target: Device
        function onCanReadChanged() { picker.visit(picker.here?.path) }
    }
    Connections {
        target: Application
        function onStateChanged() { if (Application.state === Qt.ApplicationActive) picker.again() }
    }

    ColumnLayout {
        visible: !Device.canRead
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 20 }
        spacing: 16
        Txt { text: Tr.t("browse.access"); Layout.fillWidth: true }
        Btn {
            kind: "primary"
            text: Tr.t("browse.access.allow")
            Layout.fillWidth: true
            onClicked: Device.askToRead()
        }
    }
    GridLayout {
        visible: Device.canRead
        anchors.fill: parent
        columns: Theme.width < 640 ? 1 : 2
        columnSpacing: 0
        rowSpacing: 0

        Shortcuts {
            places: picker.here?.shortcuts ?? []
            current: picker.here?.path ?? ""
            help: picker.here?.mount_first ? Tr.t("browse.mount") : picker.ios ? Tr.t("browse.ios") : ""
            Layout.fillWidth: parent.columns === 1
            Layout.fillHeight: parent.columns === 2
            onPicked: path => picker.visit(path)
        }
        ColumnLayout {
            spacing: 0

            RowLayout {
                Layout.margins: 8
                spacing: 8
                IconBtn {
                    glyph: "up"
                    text: Tr.t("browse.up")
                    enabled: Boolean(picker.here?.parent)
                    onClicked: picker.visit(picker.here.parent)
                }
                Txt {
                    // iOS : le vrai chemin commence par une longue suite de lettres et de chiffres
                    text: picker.ios ? (picker.here?.path ?? "").replace(/^.*\/Documents/, Application.name) : picker.here?.path ?? ""
                    kind: Txt.Muted
                    wrapMode: Text.NoWrap
                    elide: Text.ElideLeft
                    Layout.fillWidth: true
                }
            }
            Rectangle { implicitHeight: 1; color: Theme.line; Layout.fillWidth: true }
            Note {
                visible: picker.problem !== ""
                text: picker.problem
                Layout.fillWidth: true
                Layout.margins: 12
            }
            ListView {
                id: folders
                objectName: "folders"
                clip: true
                model: picker.here?.folders ?? []
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.preferredHeight: 360
                Layout.margins: 6
                keyNavigationEnabled: true
                ScrollBar.vertical: Scroller { }
                Wheel { view: folders; least: 1 }
                delegate: FolderRow {
                    required property var modelData
                    width: ListView.view.width
                    text: modelData.name
                    onClicked: picker.visit(modelData.path)
                }
                Txt {
                    visible: picker.here !== null && folders.count === 0
                    x: 12
                    y: 12
                    text: Tr.t("browse.empty")
                    kind: Txt.Muted
                }
            }
            Rectangle { implicitHeight: 1; color: Theme.line; Layout.fillWidth: true }
            GridLayout {
                columns: Theme.width < 640 ? 1 : 2
                columnSpacing: 16
                rowSpacing: 8
                Layout.margins: 12
                Txt {
                    text: !picker.here ? "" : picker.here.fits ? Tr.tn("browse.fits", picker.here.fits) : Tr.t("browse.nofits")
                    kind: Txt.Muted
                    Layout.fillWidth: true
                }
                Btn {
                    kind: "primary"
                    text: Tr.t("browse.choose")
                    enabled: picker.here !== null && !picker.checking
                    Layout.fillWidth: parent.columns === 1
                    onClicked: picker.pick()
                }
            }
        }
    }
}
