pragma ComponentBehavior: Bound
import QtQuick

// Taille des étoiles des derniers essais ; la dernière en grand.
Flow {
    id: sizes
    readonly property var all: Scope.sizes
    spacing: 16

    Repeater {
        model: sizes.all

        Row {
            id: size
            required property real modelData
            required property int index
            readonly property bool now: index === sizes.all.length - 1
            spacing: 8

            Txt {
                id: number
                text: Tr.num(size.modelData, 1)
                font.pixelSize: size.now ? 34 : 17
                font.weight: size.now ? Font.DemiBold : Font.Medium
                color: size.now ? Theme.text : Theme.muted
                y: size.now ? 0 : 15
            }
            Txt {
                visible: size.now
                text: Tr.t(!size.index ? "focus.unit" : size.modelData <= Math.min(...sizes.all) ? "focus.better" : "focus.worse")
                kind: Txt.Small
                color: Theme.text
                y: 19
            }
        }
    }
}
