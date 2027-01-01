pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

ApplicationWindow {
    id: window

    readonly property bool mobile: Qt.platform.os === "android" || Qt.platform.os === "ios"
    property bool leaving: false
    readonly property var pages: ({
        home: homePage, capture: capturePage, archives: archivesPage, gallery: galleryPage, sort: sortPage,
        stack: stackPage, develop: developPage, share: sharePage
    })

    width: Local.width
    height: Local.height
    minimumWidth: mobile ? 0 : 340
    minimumHeight: mobile ? 0 : 340
    visible: true
    visibility: mobile ? Window.AutomaticVisibility : Local.maximized ? Window.Maximized : Window.Windowed
    flags: Qt.Window | (mobile && Device.behindBars ? Qt.ExpandedClientAreaHint | Qt.NoTitleBarBackgroundHint : 0)
    topPadding: 0 // Qt y met déjà la place des barres du système, que chaque partie réserve elle-même
    bottomPadding: 0
    leftPadding: 0
    rightPadding: 0
    color: Theme.bg
    title: [Store.step === "home" ? "" : Tr.t("nav." + Store.step), Store.project?.name ?? "", Application.name].filter(Boolean).join(" · ")

    palette {
        window: Theme.panel
        windowText: Theme.text
        base: Theme.bg
        text: Theme.text
        button: Theme.raised
        buttonText: Theme.text
        highlight: Theme.accent
        highlightedText: Theme.inkOnAccent
    }

    onWidthChanged: remember()
    onHeightChanged: remember()
    onVisibilityChanged: {
        if (!mobile && (visibility === Window.Maximized || visibility === Window.Windowed))
            Local.maximized = visibility === Window.Maximized
    }
    function remember() {
        if (mobile || visibility !== Window.Windowed)
            return
        Local.width = width
        Local.height = height
    }

    Binding { target: Theme; property: "width"; value: window.width }
    Binding { target: Theme; property: "height"; value: window.height }
    Binding { target: Theme; property: "night"; value: Boolean(Store.settings.night) }
    Binding { target: Device; property: "awake"; value: Scope.running || Store.job?.state === "running" }

    Component.onCompleted: {
        Ui.root = window.contentItem
        Ui.toasts = toasts
        Store.start()
    }

    // ------------------------------------------------------------- fermer

    onClosing: close => {
        if (leaving)
            return
        if (Qt.platform.os === "android" && Store.step !== "home") { // bouton Retour
            close.accepted = false
            Store.go("home")
        } else if (Scope.running || Follow.on || Store.job?.state === "running") {
            close.accepted = false
            Ui.open(quitDialog, { lost: Scope.running ? "session" : Follow.on ? "follow" : "job" })
        } else if (Recipe.unsaved) { // fermer ne doit pas perdre le dernier réglage
            close.accepted = false
            leave()
        }
    }
    function leave() {
        Recipe.flush().then(() => {
            leaving = true
            window.close()
        })
    }
    Connections {
        target: Application
        function onStateChanged() {
            if (Application.state !== Qt.ApplicationActive) // le téléphone peut fermer une application cachée
                Recipe.flush()
        }
    }
    Component { id: quitDialog; QuitDialog { onAccepted: window.leave() } }

    // ------------------------------------------------------------- clavier

    Shortcut { sequence: "Ctrl+Q"; onActivated: window.close() }
    Shortcut { sequences: [StandardKey.Back]; enabled: Store.step !== "home"; onActivated: Store.go("home") }
    Repeater {
        model: Scope.stages
        Item {
            id: key
            required property string modelData
            required property int index
            Shortcut { sequence: "Ctrl+" + (key.index + 1); onActivated: Store.go(key.modelData) }
        }
    }

    // ------------------------------------------------------------- écran

    GridLayout {
        id: frame
        anchors.fill: parent
        anchors.leftMargin: window.SafeArea.margins.left
        anchors.rightMargin: window.SafeArea.margins.right
        columns: 2
        rowSpacing: 0
        columnSpacing: 0

        TopBar {
            visible: !Theme.rail
            safeTop: window.SafeArea.margins.top
            Layout.columnSpan: 2
            Layout.fillWidth: true
        }
        StepBar {
            visible: Theme.rail
            rail: true
            safeBottom: window.SafeArea.margins.bottom
            Layout.fillHeight: true
            Layout.topMargin: window.SafeArea.margins.top
        }
        ColumnLayout {
            spacing: 0
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.columnSpan: Theme.rail ? 1 : 2
            Layout.topMargin: Theme.rail ? window.SafeArea.margins.top : 0
            Layout.bottomMargin: Theme.rail || !Theme.compact ? window.SafeArea.margins.bottom : 0

            FollowBar { Layout.fillWidth: true }
            Loader {
                id: page
                Layout.fillWidth: true
                Layout.fillHeight: true
                sourceComponent: Store.trouble ? troublePage : null

                Connections {
                    target: Store
                    function onArrived() { page.show() }
                    function onStartedChanged() { page.show() }
                }
                function show() {
                    const alone = ["home", "capture", "archives", "gallery"].includes(Store.step)
                    sourceComponent = null
                    sourceComponent = alone || Store.project ? window.pages[Store.step] : needPage
                    Ui.announce(window.title)
                }
            }
        }
        StepBar {
            visible: Theme.compact && !Theme.rail
            safeBottom: window.SafeArea.margins.bottom
            Layout.columnSpan: 2
            Layout.fillWidth: true
        }
    }

    Rectangle { // en paysage, sans barre du haut, la tâche en cours reste visible
        visible: Theme.rail && chip.wanted
        anchors {
            right: parent.right
            top: parent.top
            rightMargin: 8 + window.SafeArea.margins.right
            topMargin: 8 + window.SafeArea.margins.top
        }
        width: chip.implicitWidth + 12
        height: chip.implicitHeight
        radius: Theme.radius
        color: Theme.raised
        JobChip { id: chip; anchors.centerIn: parent }
    }

    Component { id: homePage; HomePage { } }
    Component { id: capturePage; CapturePage { } }
    Component { id: archivesPage; ArchivesPage { } }
    Component { id: galleryPage; GalleryPage { } }
    Component { id: sortPage; SortPage { } }
    Component { id: stackPage; StackPage { } }
    Component { id: developPage; DevelopPage { } }
    Component { id: sharePage; SharePage { } }
    Component {
        id: needPage
        Empty {
            title: Tr.t("nav." + Store.step)
            text: Tr.t("empty.project")
            Btn {
                kind: "primary"
                text: Tr.t("empty.project.go")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.go("home")
            }
        }
    }
    Component {
        id: troublePage
        Empty {
            title: Application.name
            text: Net.errorText(Store.trouble)
            Btn {
                kind: "primary"
                text: Tr.t("common.retry")
                Layout.alignment: Qt.AlignHCenter
                onClicked: Store.start()
            }
        }
    }

    // ------------------------------------------------------------- messages

    Toasts {
        id: toasts
        lift: window.SafeArea.margins.bottom + (Theme.compact && !Theme.rail ? 70 : 22)
    }
    Item {
        id: voice
        Accessible.role: Accessible.StatusBar
        Connections {
            target: Ui
            function onAnnounced(text) { voice.Accessible.announce(text) }
        }
    }
    Connections {
        target: Store
        function onJobDone(job) {
            if (job.state === "done" && job.kind !== "follow")
                Ui.announce(Tr.t("job.done"))
            if (job.state === "done" && job.kind === "catalogue")
                Ui.toast(Tr.t("catalogue.done"))
            if (job.state === "error" && job.kind !== "follow") // la barre du suivi le dit, et la photo suivante réessaiera
                Ui.toast(Net.errorText(job.error), { error: true })
            if (job.state === "cancelled")
                Ui.toast(Tr.t({ archives: "archive.cancelled", gallery: "gallery.cancelled", follow: "follow.stopped", catalogue: "catalogue.cancelled" }[job.kind] ?? "job.cancelled"))
        }
    }
    DropArea { // déposer une recette ou une image AstroCraft n'importe où l'ouvre
        anchors.fill: parent
        onDropped: drop => {
            if (drop.urls.length === 1)
                Store.openRecipe(drop.urls[0])
        }
    }
}
