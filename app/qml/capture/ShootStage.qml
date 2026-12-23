import QtQuick
import QtQuick.Layouts
import "../logic/plan.js" as Plan

// Plan de la séance : combien de temps, quel genre d'image.
ColumnLayout {
    id: stage
    readonly property var plan: Scope.plan
    readonly property var names: plan.map(p => p.filter).filter(Boolean)
    readonly property real seconds: Plan.seconds(plan)

    spacing: 12
    Component.onCompleted: if (!Scope.plan.length) Scope.makePlan()

    Txt { text: Tr.t("plan.time"); kind: Txt.H3; Layout.fillWidth: true }
    Choice {
        label: Tr.t("plan.time")
        options: Plan.PRESETS.map(m => ({ value: m, label: Tr.duration(m * 60) }))
        value: Scope.minutes
        Layout.fillWidth: true
        onChosen: value => {
            Scope.minutes = value
            Scope.makePlan()
        }
    }
    Txt { text: Tr.t("plan.time.help"); kind: Txt.Muted; Layout.fillWidth: true }

    ColumnLayout {
        visible: Scope.rig ? Plan.bothKinds(Scope.rig) : false
        spacing: 12
        Layout.fillWidth: true

        Txt { text: Tr.t("plan.kind"); kind: Txt.H3; Layout.fillWidth: true }
        Choice {
            label: Tr.t("plan.kind")
            options: ["narrow", "broad"].map(k => ({ value: k, label: Tr.t("plan." + k) }))
            value: Scope.kind
            Layout.fillWidth: true
            onChosen: value => {
                Scope.kind = value
                Scope.makePlan()
            }
        }
        Txt { text: Tr.t("plan.kind.help"); kind: Txt.Muted; Layout.fillWidth: true }
    }
    Txt {
        text: [
            Tr.tn("plan.summary", Plan.photos(stage.plan), { time: Tr.duration(stage.seconds) }),
            stage.names.length ? Tr.t("plan.filters", { filters: Tr.list(stage.names) }) : "",
            Scope.simulated ? Tr.t("plan.simulated") : Tr.t("plan.end", { time: Tr.clock(Date.now() + stage.seconds * 1000) })
        ].filter(Boolean).join(" ")
        kind: Txt.Strong
        Layout.fillWidth: true
    }
    Disclosure {
        title: Tr.t("common.advanced")
        Layout.fillWidth: true
        PlanTable { Layout.fillWidth: true }
    }
}
