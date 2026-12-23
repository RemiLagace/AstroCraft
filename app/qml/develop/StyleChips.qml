pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Points de départ : un style règle plusieurs étapes d'un coup.
ColumnLayout {
    id: styles
    readonly property var names: Object.keys(Store.styles)
    spacing: 8

    Txt { text: Tr.t("develop.styles"); kind: Txt.Muted; Layout.fillWidth: true }
    Choice {
        label: Tr.t("develop.styles")
        options: styles.names.map(s => ({ value: s, label: Tr.t("style." + s), tip: Tr.t("style." + s + ".help") }))
        value: styles.names.find(s => Recipe.hasStyle(s))
        Layout.fillWidth: true
        onChosen: name => Recipe.useStyle(name)
    }
}
