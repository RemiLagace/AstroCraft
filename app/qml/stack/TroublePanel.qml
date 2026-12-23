pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Pourquoi l'empilement est impossible, et comment s'en sortir.
Panel {
    id: panel
    readonly property var error: Store.project?.heavy.error ?? null
    readonly property bool mixed: ["mixed_cameras", "mixed_sizes"].includes(error?.code)
    // Des photos de deux appareils ne s'empilent pas ensemble : on propose lesquelles garder
    readonly property var groups: {
        const out = {}
        if (mixed) {
            for (const f of (Store.frames ?? []).filter(f => f.kind === "light" && f.keep)) {
                const key = error.code === "mixed_sizes" ? Tr.t("fact.size.value", { w: f.width, h: f.height })
                    : Tr.t(f.filter === "RGB" ? "stack.colour" : "stack.mono")
                out[key] = (out[key] ?? []).concat([f.id])
            }
        }
        return Object.keys(out).map(k => ({ name: k, ids: out[k] }))
    }

    border.color: Theme.warn
    onMixedChanged: if (mixed) Net.attempt(Store.framesOnce())
    Component.onCompleted: if (mixed) Net.attempt(Store.framesOnce())

    Note { text: panel.error ? Net.errorText(panel.error) : ""; Layout.fillWidth: true }
    Repeater {
        model: panel.groups
        Btn {
            required property var modelData
            text: Tr.tn("stack.keeponly", modelData.ids.length, { name: modelData.name })
            Layout.maximumWidth: panel.width - 40
            onClicked: {
                const others = panel.groups.filter(g => g.name !== modelData.name).reduce((all, g) => all.concat(g.ids), [])
                Sorting.setKeep(others, false)
            }
        }
    }
    Btn { visible: !panel.mixed; text: Tr.t("stack.gosort"); onClicked: Store.go("sort") }
}
