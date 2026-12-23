import QtQuick

// Nombre écrit à la main ; `committed` seulement s'il se lit, avec point ou virgule.
Input {
    id: field
    property real value: 0
    property bool filled: true // faux : champ laissé vide au départ
    property bool signedValue: false
    property bool decimals: false
    readonly property real parsed: parseFloat(text.replace(",", ".").replace("−", "-"))
    signal entered(real value)

    // Les claviers de téléphone n'offrent pas toujours le signe moins avec les chiffres
    inputMethodHints: signedValue ? Qt.ImhPreferNumbers : decimals ? Qt.ImhFormattedNumbersOnly : Qt.ImhDigitsOnly
    validator: RegularExpressionValidator {
        regularExpression: field.decimals ? /[-−]?\d{0,4}([.,]\d{0,6})?/ : /\d{0,5}/
    }
    onCommitted: {
        if (!isNaN(parsed))
            entered(parsed)
        refresh()
    }
    onValueChanged: if (!activeFocus) refresh()
    Component.onCompleted: refresh()

    function refresh() {
        if (filled)
            text = String(value)
    }
}
