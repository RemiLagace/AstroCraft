import QtQuick
import QtQuick.Layouts

// Brancher un télescope, ou en essayer un simulé.
Empty {
    id: page
    readonly property string driver: Local.driver === "indi" ? "indi" : "alpaca"
    property bool busy: false

    glyph: "telescope"
    title: Tr.t("connect.title")

    function connect(body) {
        busy = true
        Scope.command("connect", body).then(() => busy = false)
    }

    Choice {
        label: Tr.t("connect.kind")
        options: ["alpaca", "indi"].map(d => ({ value: d, label: Tr.t("connect." + d) }))
        value: page.driver
        Layout.alignment: Qt.AlignHCenter
        Layout.maximumWidth: parent.width
        onChosen: value => Local.driver = value
    }
    Txt {
        text: Tr.t("connect." + page.driver + ".help")
        color: Theme.muted
        horizontalAlignment: Text.AlignHCenter
        Layout.fillWidth: true
    }
    SmartSearch {
        visible: page.driver === "alpaca"
        busy: page.busy
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: true
        Layout.maximumWidth: 380
        onChosen: (host, port) => page.connect({ driver: "alpaca", host: host, port: port })
    }
    AddressForm {
        visible: page.driver === "indi"
        busy: page.busy
        main: true
        host: Store.settings.indi_host || "localhost"
        port: Store.settings.indi_port || 7624
        Layout.alignment: Qt.AlignHCenter
        Layout.fillWidth: true
        Layout.maximumWidth: 380
        onChosen: (host, port) => {
            Store.saveSettings({ indi_host: host, indi_port: port })
            page.connect({ driver: "indi", host: host, port: port })
        }
    }
    Disclosure {
        visible: page.driver === "indi"
        title: Tr.t("connect.what")
        Layout.fillWidth: true
        Txt { text: Tr.t("connect.what.text"); kind: Txt.Muted; Layout.fillWidth: true }
    }
    Btn {
        visible: page.driver === "alpaca"
        glyph: "download"
        text: Tr.t("home.gallery")
        Layout.alignment: Qt.AlignHCenter
        onClicked: Store.go("gallery")
    }
    Txt {
        text: Tr.t("connect.or")
        color: Theme.muted
        horizontalAlignment: Text.AlignHCenter
        Layout.fillWidth: true
        Layout.topMargin: 10
    }
    Btn {
        glyph: "simulator"
        text: Tr.t("connect.simulator")
        enabled: !page.busy
        Layout.alignment: Qt.AlignHCenter
        onClicked: page.connect({ driver: "simulator" })
    }
}
