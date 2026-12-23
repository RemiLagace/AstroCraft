pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Télescopes intelligents : cherchés sur le réseau ; l'adresse à la main reste en secours.
ColumnLayout {
    id: search
    property bool busy: false
    property bool searching: false
    property var found: null
    signal chosen(string host, int port)

    spacing: 14

    function pick(host, port) {
        Local.alpacaHost = host
        Local.alpacaPort = port
        chosen(host, port)
    }

    Btn {
        kind: "primary"
        text: Tr.t(search.searching ? "connect.searching" : "connect.search")
        enabled: !search.searching && !search.busy
        Layout.fillWidth: true
        onClicked: {
            search.searching = true
            search.found = null
            Net.attempt(Net.get("rig/discover")).then(list => {
                search.searching = false
                search.found = list ?? null
                manual.opened = !list?.length
            })
        }
    }
    Repeater {
        model: search.found ?? []

        Btn {
            id: device
            required property var modelData
            kind: "accent"
            text: (modelData.name || modelData.host) + "  ·  " + modelData.host + ":" + modelData.port
            enabled: !search.busy
            Layout.fillWidth: true
            onClicked: search.pick(modelData.host, modelData.port)
        }
    }
    Txt {
        visible: search.found?.length === 0
        text: Tr.t("connect.nothing")
        kind: Txt.Muted
        Layout.fillWidth: true
    }
    Disclosure {
        id: manual
        title: Tr.t("connect.manual")
        opened: Local.alpacaHost !== ""
        Layout.fillWidth: true

        AddressForm {
            busy: search.busy
            host: Local.alpacaHost
            port: Local.alpacaPort
            Layout.fillWidth: true
            onChosen: (host, port) => search.pick(host, port)
        }
    }
}
