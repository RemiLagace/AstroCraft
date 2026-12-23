pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Liste de faits : [{name, value}]
GridLayout {
    id: facts
    property var lines: []

    columns: 2
    columnSpacing: 18
    rowSpacing: 6

    Repeater {
        model: facts.lines.length * 2

        Txt {
            required property int index
            readonly property var row: facts.lines[index >> 1]
            text: index % 2 ? row?.value ?? "" : row?.name ?? ""
            kind: Txt.Muted
            color: index % 2 ? Theme.text : Theme.muted
            Layout.fillWidth: index % 2 === 1
            Layout.maximumWidth: index % 2 ? -1 : 190
            Layout.alignment: Qt.AlignTop
        }
    }
}
