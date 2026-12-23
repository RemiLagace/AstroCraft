import QtQuick
import QtQuick.Layouts
import "../logic/cities.js" as Cities

// Lieu d'observation : la ville la plus proche, ou une position précise.
ColumnLayout {
    id: form
    signal saved()
    property real latitude: Store.settings.latitude ?? NaN
    property real longitude: Store.settings.longitude ?? NaN

    spacing: 14

    function save() {
        const ok = Math.abs(latitude) <= 90 && Math.abs(longitude) <= 180
        if (!ok) {
            Ui.toast(Tr.t("location.missing"), { error: true })
            return
        }
        Store.saveSettings({ latitude: latitude, longitude: longitude }).then(() => {
            Scope.targets = null
            Scope.loadTargets()
        })
        saved()
    }

    Txt { text: Tr.t("location.help"); kind: Txt.Muted; Layout.fillWidth: true }
    Labelled {
        text: Tr.t("location.city")
        Layout.fillWidth: true
        Select {
            label: Tr.t("location.city")
            options: Cities.CITIES.map((c, i) => ({ value: i, label: c[0] }))
            choice: Cities.CITIES.findIndex(c => c[1] === form.latitude && c[2] === form.longitude)
            displayText: currentIndex < 0 ? Tr.t("location.choose") : currentText
            Layout.fillWidth: true
            onChosen: i => {
                form.latitude = Cities.CITIES[i][1]
                form.longitude = Cities.CITIES[i][2]
            }
        }
    }
    Disclosure {
        title: Tr.t("location.exact")
        Layout.fillWidth: true

        RowLayout {
            spacing: 12
            Layout.fillWidth: true
            Labelled {
                text: Tr.t("location.latitude")
                Layout.fillWidth: true
                NumberInput {
                    label: Tr.t("location.latitude")
                    decimals: true
                    signedValue: true
                    filled: !isNaN(form.latitude)
                    value: form.latitude
                    Layout.fillWidth: true
                    onEntered: v => form.latitude = v
                }
            }
            Labelled {
                text: Tr.t("location.longitude")
                Layout.fillWidth: true
                NumberInput {
                    label: Tr.t("location.longitude")
                    decimals: true
                    signedValue: true
                    filled: !isNaN(form.longitude)
                    value: form.longitude
                    Layout.fillWidth: true
                    onEntered: v => form.longitude = v
                }
            }
        }
        Txt { text: Tr.t("location.exact.help"); kind: Txt.Small; Layout.fillWidth: true }
    }
    Btn {
        kind: "primary"
        text: Tr.t("common.continue")
        onClicked: form.save()
    }
}
