pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Photos gardées dans un télescope intelligent : les voir, puis les copier dans un projet.
ScrollPage {
    id: page
    spacing: 14
    Component.onCompleted: {
        if (!Gallery.sets && !Gallery.searching)
            Gallery.search()
        if (Store.hasProject) // pour savoir de quel objet est ce projet
            Net.attempt(Store.framesOnce())
    }

    Txt { text: Tr.t("gallery.title"); kind: Txt.H1; Layout.fillWidth: true }
    Txt { text: Tr.t("gallery.help"); kind: Txt.Muted; Layout.fillWidth: true }
    Txt { visible: Gallery.phone; text: Tr.t("gallery.phone"); kind: Txt.Muted; Layout.fillWidth: true }
    Searching { visible: Gallery.searching; text: Tr.t("gallery.searching"); Layout.fillWidth: true }
    Note {
        visible: Gallery.error !== null
        text: Gallery.error ? Net.errorText(Gallery.error) : ""
        Layout.fillWidth: true
    }
    Txt {
        visible: Gallery.sets !== null
        text: Tr.t(Gallery.sets?.length ? "gallery.found" : "gallery.empty", { host: Gallery.host })
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    Btn { visible: !Gallery.searching; text: Tr.t("gallery.refresh"); onClicked: Gallery.search() }
    Disclosure {
        visible: !Gallery.searching
        title: Tr.t("connect.manual")
        opened: Gallery.error !== null
        Layout.fillWidth: true

        RowLayout {
            spacing: 10
            Layout.fillWidth: true
            Layout.maximumWidth: 480

            Input {
                id: field
                readonly property string host: text.trim()
                text: Local.galleryHost
                label: Tr.t("connect.host")
                maximumLength: 253
                inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase
                Layout.fillWidth: true
                onAccepted: if (host !== "") Gallery.search(host)
            }
            Btn { text: Tr.t("gallery.look"); enabled: field.host !== ""; onClicked: Gallery.search(field.host) }
        }
    }
    Repeater {
        model: Gallery.sets ?? []
        GallerySet {
            required property var modelData
            found: modelData
            Layout.fillWidth: true
        }
    }
}
