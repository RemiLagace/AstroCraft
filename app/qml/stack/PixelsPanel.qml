pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Défauts du capteur, entourés sur une vraie photo.
DefectPanel {
    id: panel
    topic: "pixels"
    readonly property var all: data_ ? data_.dead.concat(data_.isolated) : []
    readonly property var choice: Store.project?.pixels ?? data_?.choice ?? ({ dead: true, isolated: true, keep: [] })
    readonly property var defect: all[view.current] ?? null
    readonly property var kinds: data_ ? ["dead", "isolated"].filter(k => data_.total[k]) : []
    readonly property bool partial: data_ !== null && (data_.isolated.length < data_.total.isolated
        || data_.dead.reduce((n, d) => n + d.count, 0) < data_.total.dead)

    none: data_ !== null && !all.length

    function group(d) { return d.kind === "dead" ? "dead" : "isolated" }
    function same(a, b) { return a.every((v, i) => v === b[i]) }
    function kept(d) { return !choice[group(d)] || choice.keep.some(b => same(b, d.box)) }
    function set(name, value) {
        const next = Object.assign({}, choice)
        next[name] = value
        save(next)
    }
    function ellipse(d, k) {
        const r = view.photoSize.width / 85 // jamais nulle, même quand la liste vient d’être vidée
        const [x0, y0, x1, y1] = d.box
        const cx = (x0 + x1 + 1) / 2 * k, cy = (y0 + y1 + 1) / 2 * k
        const rx = (r + (x1 - x0) / 2) * k, ry = (r + (y1 - y0) / 2) * k
        return `M${cx - rx} ${cy}a${rx} ${ry} 0 1 0 ${2 * rx} 0a${rx} ${ry} 0 1 0 ${-2 * rx} 0z`
    }
    function nearest(x, y) {
        let best = -1, least = Infinity
        all.forEach((d, i) => {
            const far = Math.hypot((d.box[0] + d.box[2]) / 2 - x, (d.box[1] + d.box[3]) / 2 - y)
            if (far < least)
                [best, least] = [i, far]
        })
        if (least * view.ratio < Math.max(30, data_.width / 60 * view.ratio))
            view.current = best
    }

    GridLayout {
        columns: Theme.width < 760 ? 1 : 2
        columnSpacing: 18
        rowSpacing: 16
        uniformCellWidths: columns > 1
        Layout.fillWidth: true
        Repeater {
            model: panel.kinds
            DefectRule {
                required property string modelData
                topic: "pixels"
                title: Tr.tn("pixels." + modelData, panel.data_?.total[modelData] ?? 0)
                help: Tr.t("pixels." + modelData + ".help")
                yes: Tr.t("pixels.fix")
                swatch: modelData === "dead" ? Theme.accent : Theme.warn
                fixed: panel.choice[modelData]
                onAnswered: fix => panel.set(modelData, fix)
            }
        }
    }
    DefectView {
        id: view
        topic: "pixels"
        photo: panel.data_ ? Store.path("/pixels/photo") + "?v=" + encodeURIComponent(panel.data_.photo) : ""
        photoSize: panel.data_ ? Qt.size(panel.data_.width, panel.data_.height) : Qt.size(3, 2)
        alt: panel.data_ ? Tr.t("pixels.photo.alt", { name: panel.data_.photo }) : ""
        count: panel.all.length
        what: !panel.defect ? "" : panel.defect.count > 1 ? Tr.tn("pixels.kind.group", panel.defect.count) : Tr.t("pixels.kind." + panel.defect.kind)
        where: Tr.t("pixels.position", { i: Tr.num(current + 1), n: Tr.num(count) })
        zoom: panel.defect ? Store.path(`/pixels/zoom?x=${Math.round((panel.defect.box[0] + panel.defect.box[2]) / 2)}&y=${Math.round((panel.defect.box[1] + panel.defect.box[3]) / 2)}`) : ""
        zoomAlt: Tr.t("pixels.zoom.alt")
        yes: Tr.t("pixels.fix")
        allowed: panel.defect !== null && panel.choice[panel.group(panel.defect)]
        fixed: panel.defect !== null && !panel.kept(panel.defect)
        caption: panel.data_ ? Tr.t("pixels.legend", { name: panel.data_.photo }) + (panel.partial ? " " + Tr.t("pixels.some", { n: Tr.num(count) }) : "") : ""
        Layout.fillWidth: true
        onTapped: (x, y) => panel.nearest(x, y)
        onAnswered: fix => {
            const box = panel.defect.box
            panel.set("keep", fix ? panel.choice.keep.filter(b => !panel.same(b, box)) : panel.choice.keep.concat([box]))
        }

        Repeater {
            model: panel.all
            Mark {
                required property var modelData
                required property int index
                path: panel.ellipse(modelData, view.ratio)
                ink: modelData.kind === "dead" ? Theme.accent : Theme.warn
                kept: panel.kept(modelData)
                current: index === view.current
            }
        }
    }
}
