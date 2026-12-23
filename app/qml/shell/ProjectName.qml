import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Nom du projet ouvert ; un clic permet de le changer.
AbstractButton {
    id: name

    text: Store.project?.name ?? ""
    implicitHeight: 40
    implicitWidth: Math.min(words.implicitWidth + 46, 320)
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.Button
    Accessible.name: text
    Accessible.description: Tr.t("project.rename")
    onClicked: Ui.open(rename)

    contentItem: RowLayout {
        spacing: 8
        Txt {
            id: words
            text: name.text
            wrapMode: Text.NoWrap
            elide: Text.ElideRight
            Layout.fillWidth: true
            Layout.leftMargin: 10
        }
        Icon { name: "pencil"; size: 14; color: Theme.muted; Layout.rightMargin: 8 }
    }
    background: Rectangle {
        radius: Theme.radius
        color: name.hovered ? Theme.hover : "transparent"
        FocusRing { shown: name.visualFocus; gap: 0 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    Tip { text: Tr.t("project.rename"); shown: name.hovered }
    Component { id: rename; RenameDialog { } }
}
