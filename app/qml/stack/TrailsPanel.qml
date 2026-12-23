pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Traces de satellites, surlignées photo par photo.
DefectPanel {
    id: panel
    topic: "trails"
    readonly property var all: data_?.trails ?? []
    readonly property var choice: Store.project?.trails ?? data_?.choice ?? ({ mask: true, keep: [] })
    readonly property var trail: all[view.current] ?? null
    readonly property var photo: trail ? data_.photos[trail.photo] : null

    none: data_ !== null && !all.length

    function name(d) { return [d.photo].concat(d.line) }
    function same(a, b) { return a.every((v, i) => v === b[i]) }
    function kept(d) { return !choice.mask || choice.keep.some(k => same(k, name(d))) }
    /// Deux traits de chaque côté du couloir : la trace reste visible au milieu.
    function outline(d, k) {
        const [x0, y0, x1, y1] = d.line
        const length = Math.hypot(x1 - x0, y1 - y0) || 1
        const side = Math.max(d.half * 1.3, view.photoSize.width / 130)
        const nx = -(y1 - y0) / length * side, ny = (x1 - x0) / length * side
        return "M" + [[x0 + nx, y0 + ny], [x1 + nx, y1 + ny], [x1 - nx, y1 - ny], [x0 - nx, y0 - ny]].map(p => p[0] * k + " " + p[1] * k).join("L") + "z"
    }
    function nearest(x, y) {
        let best = -1, least = Infinity
        all.forEach((d, i) => {
            if (d.photo !== trail.photo)
                return
            const [x0, y0, x1, y1] = d.line
            const long = (x1 - x0) ** 2 + (y1 - y0) ** 2 || 1
            const at = Math.min(1, Math.max(0, ((x - x0) * (x1 - x0) + (y - y0) * (y1 - y0)) / long))
            const far = Math.hypot(x0 + at * (x1 - x0) - x, y0 + at * (y1 - y0) - y)
            if (far < least)
                [best, least] = [i, far]
        })
        if (best >= 0 && least * view.ratio < 40)
            view.current = best
    }

    DefectRule {
        topic: "trails"
        title: Tr.tn("trails.found", panel.all.length) + " " + Tr.tn("trails.photos", Object.keys(panel.data_?.photos ?? {}).length)
        help: Tr.t("trails.keep.help")
        fixed: panel.choice.mask
        onAnswered: fix => panel.save(Object.assign({}, panel.choice, { mask: fix }))
    }
    DefectView {
        id: view
        readonly property string id_: panel.trail ? encodeURIComponent(panel.trail.photo) : ""
        topic: "trails"
        sideBySide: false
        photo: panel.trail ? Store.path("/trails/" + id_ + "/photo") : ""
        photoSize: panel.photo ? Qt.size(panel.photo.width, panel.photo.height) : Qt.size(3, 2)
        alt: panel.photo ? Tr.t("trails.photo.alt", { name: panel.photo.name }) : ""
        count: panel.all.length
        what: Tr.t("trails.position", { i: Tr.num(current + 1), n: Tr.num(count) })
        where: panel.photo ? Tr.filterLong(panel.photo.filter) : ""
        zoom: panel.trail ? Store.path("/trails/" + id_ + "/zoom?" + ["x0", "y0", "x1", "y1"].map((k, i) => k + "=" + panel.trail.line[i]).join("&")) : ""
        zoomAlt: Tr.t("trails.zoom.alt")
        allowed: panel.choice.mask
        fixed: panel.trail !== null && !panel.kept(panel.trail)
        caption: panel.photo ? Tr.t("trails.legend", { name: panel.photo.name }) : ""
        Layout.fillWidth: true
        onTapped: (x, y) => panel.nearest(x, y)
        onAnswered: fix => {
            const mine = panel.name(panel.trail)
            const keep = fix ? panel.choice.keep.filter(k => !panel.same(k, mine)) : panel.choice.keep.concat([mine])
            panel.save(Object.assign({}, panel.choice, { keep: keep }))
        }

        Repeater {
            model: panel.all
            Mark {
                required property var modelData
                required property int index
                visible: modelData.photo === panel.trail?.photo
                path: visible ? panel.outline(modelData, view.ratio) : ""
                kept: panel.kept(modelData)
                current: index === view.current
            }
        }
    }
}
