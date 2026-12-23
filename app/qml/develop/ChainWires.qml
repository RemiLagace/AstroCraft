pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Shapes

// Fils entre les étapes. Pointillé : à mettre à jour, ou étoiles à l'abri.
Item {
    id: wires
    required property Chain chain
    readonly property int split: chain.split

    /// De la carte `i` à la suivante.
    function link(i) {
        const x0 = chain.leftOf(i) + chain.wide, x1 = chain.leftOf(i + 1)
        const y0 = chain.topOf(i) + chain.tall * (i === 3 ? 0.35 : 0.5)
        const y1 = chain.topOf(i + 1) + chain.tall * (i + 1 === split ? 0.35 : 0.5)
        const c = Math.max(6, (x1 - x0) / 2)
        return `M${x0} ${y0}C${x0 + c} ${y0} ${x1 - c} ${y1} ${x1} ${y1}`
    }
    /// Le fil des étoiles descend tout de suite dans son couloir, sous les cartes.
    function starPath() {
        const x0 = chain.leftOf(3) + chain.wide, y0 = chain.topOf(3) + chain.tall * 0.75
        const x1 = chain.leftOf(split), y1 = chain.topOf(split) + chain.tall * 0.75
        return `M${x0} ${y0}C${x0 + 10} ${y0} ${x0 + 2} 134 ${x0 + 18} 134L${x1 - 18} 134C${x1 - 2} 134 ${x1 - 10} ${y1} ${x1} ${y1}`
    }

    Repeater {
        model: Math.max(0, wires.chain.ids.length - 1)
        Wire {
            required property int index
            readonly property string state_: Dev.stateOf(wires.chain.ids[index + 1])
            path: wires.link(index)
            ink: state_ === "fresh" ? Theme.accent : Theme.lineStrong
            dashed: state_ === "todo"
        }
    }
    Wire { path: wires.split > 0 ? wires.starPath() : ""; dashed: true }

    component Wire: Shape {
        id: wire
        property string path
        property color ink: Theme.lineStrong
        property bool dashed: false
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeColor: wire.ink
            strokeWidth: 2
            strokeStyle: wire.dashed ? ShapePath.DashLine : ShapePath.SolidLine
            dashPattern: [1, 2.5]
            capStyle: ShapePath.RoundCap
            fillColor: "transparent"
            PathSvg { path: wire.path }
        }
    }
}
