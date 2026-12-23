pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Nuages partiels : la zone voilée est surlignée.
DefectPanel {
    id: panel
    topic: "clouds"
    readonly property var all: data_?.clouds ?? []
    readonly property var choice: Store.project?.clouds ?? data_?.choice ?? ({ mask: true, keep: [] })
    readonly property var cloud: all[view.current] ?? null
    readonly property bool kept: cloud !== null && (!choice.mask || choice.keep.includes(cloud.photo))

    none: data_ !== null && !all.length

    /// Cases voilées (`edge` faux), ou seulement le trait de leur bord extérieur.
    function outline(d, k, edge) {
        const w = d.width * k / d.zones[0].length, v = d.height * k / d.zones.length
        const on = (y, x) => d.zones[y]?.[x] === "1"
        let out = ""
        for (let y = 0; y < d.zones.length; y++) {
            for (let x = 0; x < d.zones[y].length; x++) {
                if (!on(y, x))
                    continue
                const x0 = x * w, y0 = y * v, x1 = (x + 1) * w, y1 = (y + 1) * v
                if (!edge) {
                    out += `M${x0} ${y0}H${x1}V${y1}H${x0}Z`
                    continue
                }
                if (!on(y - 1, x)) out += `M${x0} ${y0}H${x1}`
                if (!on(y + 1, x)) out += `M${x0} ${y1}H${x1}`
                if (!on(y, x - 1)) out += `M${x0} ${y0}V${y1}`
                if (!on(y, x + 1)) out += `M${x1} ${y0}V${y1}`
            }
        }
        return out
    }

    DefectRule {
        topic: "clouds"
        title: Tr.tn("clouds.found", panel.all.length)
        help: Tr.t("clouds.keep.help")
        fixed: panel.choice.mask
        onAnswered: fix => panel.save(Object.assign({}, panel.choice, { mask: fix }))
    }
    DefectView {
        id: view
        readonly property string id_: panel.cloud ? encodeURIComponent(panel.cloud.photo) : ""
        topic: "clouds"
        photo: panel.cloud ? Store.path("/trails/" + id_ + "/photo") : ""
        photoSize: panel.cloud ? Qt.size(panel.cloud.width, panel.cloud.height) : Qt.size(3, 2)
        alt: panel.cloud ? Tr.t("clouds.photo.alt", { name: panel.cloud.name }) : ""
        count: panel.all.length
        what: Tr.t("clouds.position", { i: Tr.num(current + 1), n: Tr.num(count) })
        where: panel.cloud ? Tr.filterLong(panel.cloud.filter) : ""
        zoom: panel.cloud ? Store.path("/clouds/" + id_ + "/zoom") : ""
        zoomAlt: Tr.t("clouds.zoom.alt")
        detail: panel.cloud ? Tr.t("clouds.loss", { part: Tr.percent(panel.cloud.part), loss: Tr.percent(1 - panel.cloud.veil) }) : ""
        allowed: panel.choice.mask
        fixed: !panel.kept
        caption: panel.cloud ? Tr.t("clouds.legend", { name: panel.cloud.name }) : ""
        Layout.fillWidth: true
        onAnswered: fix => {
            const mine = panel.cloud.photo
            const keep = fix ? panel.choice.keep.filter(k => k !== mine) : panel.choice.keep.concat([mine])
            panel.save(Object.assign({}, panel.choice, { keep: keep }))
        }

        Mark {
            path: panel.cloud ? panel.outline(panel.cloud, view.ratio, false) : ""
            ink: "transparent"
            wash: Qt.alpha(Theme.warn, 0.16)
            visible: !panel.kept
        }
        Mark {
            path: panel.cloud ? panel.outline(panel.cloud, view.ratio, true) : ""
            kept: panel.kept
        }
    }
}
