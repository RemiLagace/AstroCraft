import QtQuick

Note {
    readonly property var lines: Object.entries(Store.project?.ignored ?? {}).filter(e => e[1] > 0).map(e => Tr.tn("ignored." + e[0], e[1]))
    visible: lines.length > 0
    text: lines.join(" ")
}
