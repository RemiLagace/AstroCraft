pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

// Liste déroulante. `options` : [{value, label}]
ComboBox {
    id: select
    property var options: []
    property var choice
    property string label
    signal chosen(var value)

    model: options
    textRole: "label"
    valueRole: "value"
    currentIndex: options.findIndex(o => o.value === choice)
    implicitHeight: Theme.compact ? 44 : 40
    implicitContentWidthPolicy: ComboBox.WidestText
    leftPadding: 12
    font.pixelSize: 15
    focusPolicy: Qt.StrongFocus
    Accessible.name: label
    onActivated: index => chosen(options[index].value)

    contentItem: Text {
        text: select.displayText
        textFormat: Text.PlainText
        color: Theme.text
        font: select.font
        elide: Text.ElideRight
        verticalAlignment: Text.AlignVCenter
    }
    indicator: Icon {
        x: select.width - width - 12
        y: (select.height - height) / 2
        name: "down"
        size: 15
        color: Theme.muted
    }
    background: Rectangle {
        radius: Theme.radius
        color: select.hovered ? Theme.hover : Theme.bg
        border.color: Theme.lineStrong

        FocusRing { shown: select.visualFocus }
    }
    delegate: ItemDelegate {
        id: row
        required property var modelData
        required property int index
        width: ListView.view.width
        height: Theme.compact ? 44 : 34
        text: modelData.label
        highlighted: select.highlightedIndex === index
        contentItem: Text {
            text: row.text
            textFormat: Text.PlainText
            color: select.currentIndex === row.index ? Theme.accent : Theme.text
            font.pixelSize: 15
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }
        background: Rectangle { color: row.highlighted || row.hovered ? Theme.hover : "transparent" }
    }
    popup: Popup {
        y: select.height + 4
        width: select.width
        height: Math.min(contentItem.implicitHeight + 8, Theme.height * 0.6)
        padding: 4
        contentItem: ListView {
            id: list
            clip: true
            implicitHeight: contentHeight
            model: select.popup.visible ? select.delegateModel : null
            currentIndex: select.highlightedIndex
            ScrollBar.vertical: Scroller { }
            Wheel { view: list; least: 1 }
        }
        background: Rectangle {
            color: Theme.panel
            border.color: Theme.lineStrong
            radius: Theme.radius
        }
    }
}
