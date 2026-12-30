pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Un réglage par paramètre de l'étape ; l'équilibre rouge, vert, bleu reste replié.
ColumnLayout {
    id: panel
    // Ces deux étapes ont leur propre panneau : ne rien afficher le temps qu'il remplace celui-ci
    readonly property var step: ["crop", "palette"].includes(Dev.node) ? null : Recipe.stepOf(Dev.node)
    readonly property var tints: ["red", "green", "blue"]
    readonly property var all: Object.entries(step?.params ?? {}).filter(e => e[1]).map(e => ({ name: e[0], limits: e[1] }))
    readonly property var extra: all.filter(p => tints.includes(p.name))

    spacing: 16

    Histogram {
        visible: Dev.canBurn && Dev.histogram !== null
        Layout.fillWidth: true
    }
    Repeater {
        model: panel.all.filter(p => !panel.tints.includes(p.name))
        Loader {
            id: entry
            required property var modelData
            Layout.fillWidth: true
            sourceComponent: modelData.name === "gradient" ? levels : slider
            Component { id: slider; ParamSlider { name: entry.modelData.name; limits: entry.modelData.limits } }
            Component { id: levels; GradientPanel { limits: entry.modelData.limits } }
        }
    }
    Note { // sous le curseur : sur un téléphone, il doit rester à portée du pouce
        visible: Dev.burntStep !== "" && Dev.burntStep === Dev.node
        text: Tr.t("develop.burnt.warning")
        color: Theme.alert
        Layout.fillWidth: true
    }
    ViewSwitch {
        visible: Dev.canBurn && (Dev.burnt || Dev.burntStep === Dev.node)
        text: Tr.t("develop.burnt")
        help: Tr.t("develop.burnt.help")
        on: Dev.burnt
        Layout.fillWidth: true
        onFlipped: Dev.lookBurnt(!Dev.burnt)
    }
    Disclosure {
        visible: panel.extra.length > 0
        title: Tr.t("develop.balance")
        Layout.fillWidth: true
        Repeater {
            model: panel.extra
            ParamSlider {
                required property var modelData
                name: modelData.name
                limits: modelData.limits
                Layout.fillWidth: true
            }
        }
    }
}
