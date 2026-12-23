import QtQuick
import QtQuick.Layouts

// Choix général pour une sorte de défaut.
ColumnLayout {
    id: rule
    property string topic
    property string title
    property string help
    property string yes: Tr.t(topic + ".remove")
    property bool fixed: true
    property color swatch: "transparent"
    signal answered(bool fix)

    spacing: 6
    Layout.fillWidth: true
    Layout.alignment: Qt.AlignTop

    RowLayout {
        spacing: 8
        Layout.fillWidth: true
        Rectangle {
            visible: rule.swatch.a > 0
            implicitWidth: 12
            implicitHeight: 12
            radius: 6
            color: "transparent"
            border { width: 2; color: rule.swatch }
        }
        Txt { text: rule.title; kind: Txt.H3; Layout.fillWidth: true }
    }
    Txt { text: rule.help; kind: Txt.Muted; Layout.fillWidth: true }
    Choice {
        label: rule.title
        options: [{ value: true, label: rule.yes }, { value: false, label: Tr.t(rule.topic + ".keep") }]
        value: rule.fixed
        Layout.fillWidth: true
        onChosen: value => rule.answered(value)
    }
}
