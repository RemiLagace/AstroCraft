import QtQuick
import QtQuick.Layouts

// Suivi d'une capture, sur tous les écrans : ce qui est arrivé du télescope, et où en est l'image.
Rectangle {
    id: bar
    visible: Follow.on
    implicitHeight: row.implicitHeight + 12
    color: Theme.accentSoft

    RowLayout {
        id: row
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 16; rightMargin: 12 }
        spacing: 12

        Icon { name: Follow.state?.state === "lost" ? "warn" : "telescope"; size: 18; color: Theme.accent }
        GridLayout {
            columns: Theme.compact ? 1 : 2
            columnSpacing: 24
            rowSpacing: 2
            Layout.fillWidth: true

            // Une ligne chacun, toujours : sinon la photo changerait de taille à chaque étape du calcul
            Txt {
                text: Follow.received
                font.pixelSize: 14
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                Layout.fillWidth: Theme.compact
            }
            Txt {
                text: Follow.image
                kind: Txt.Muted
                wrapMode: Text.NoWrap
                elide: Text.ElideRight
                Layout.fillWidth: true
            }
        }
        ProgressLine {
            visible: !Theme.compact
            opacity: Follow.working ? 1 : 0
            value: Follow.working ? Store.job.progress : 0
            label: Tr.t("job.follow")
            color: Theme.bg
        }
        Btn { small: true; text: Tr.t(Theme.compact ? "follow.stop.short" : "follow.stop"); tip: Tr.t("follow.stop"); onClicked: Follow.stop() }
    }
}
