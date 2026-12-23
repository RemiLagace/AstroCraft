pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

// Messages passagers, devant tout le reste, fenêtres comprises.
Popup {
    id: toasts
    property real lift: 22

    function add(text, options) {
        while (list.count > 2)
            list.remove(0)
        list.append({ words: text, bad: Boolean(options?.error), action: options?.action ?? "" })
        if (options?.run)
            runs[text] = options.run
    }
    function clearErrors() {
        for (let i = list.count - 1; i >= 0; i--)
            if (list.get(i).bad)
                list.remove(i)
    }
    property var runs: ({})

    parent: Overlay.overlay
    z: 1000
    visible: list.count > 0
    closePolicy: Popup.NoAutoClose
    padding: 0
    margins: 8
    width: Math.min(620, Theme.width * 0.92)
    x: (Theme.width - width) / 2
    y: Theme.height - height - lift
    background: null

    contentItem: Column {
        spacing: 8

        Repeater {
            model: ListModel { id: list }

            Rectangle {
                id: toast
                required property int index
                required property string words
                required property bool bad
                required property string action

                width: toasts.width
                implicitHeight: row.implicitHeight + 16
                radius: Theme.radius
                color: Theme.raised
                border.color: bad ? Theme.warn : Theme.lineStrong
                Accessible.role: Accessible.AlertMessage
                Accessible.name: words

                RowLayout {
                    id: row
                    anchors { fill: parent; leftMargin: 18; rightMargin: 8 }
                    spacing: 14

                    Txt {
                        text: toast.words
                        Layout.fillWidth: true
                    }
                    LinkBtn {
                        visible: toast.action !== ""
                        text: toast.action
                        onClicked: {
                            const run = toasts.runs[toast.words]
                            list.remove(toast.index)
                            run?.()
                        }
                    }
                    IconBtn {
                        glyph: "close"
                        text: Tr.t("common.close")
                        onClicked: list.remove(toast.index)
                    }
                }
                Timer {
                    running: toast.action === ""
                    interval: toast.bad ? 12000 : 5000
                    onTriggered: list.remove(toast.index)
                }
            }
        }
    }
}
