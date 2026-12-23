import QtQuick

// L'image finale, avec le cadre du fond d'écran si ce format est coché.
Rectangle {
    id: final
    color: "#000000"
    clip: true

    function load() {
        picture.forget()
        picture.ask(Store.path("/preview"), JSON.stringify({ recipe: Recipe.value }))
    }
    Component.onCompleted: load()

    LatestImage {
        id: picture
        onDone: headers => {
            const size = Dev.numbers(headers["x-size"], 2)
            Wallpaper.imageWidth = size ? size[0] : 0
            Wallpaper.ratio = size ? size[0] / size[1] : view.whole.width / view.whole.height
        }
        onFailed: (status, text) => Ui.toast(Net.errorText(Net.failure(status, text)), { error: true })
    }
    Connections {
        target: Store
        function onJobDone(job) { if (job.kind === "build" && job.state === "done") final.load() }
    }
    ZoomView {
        id: view
        anchors.fill: parent
        image: picture.image
        alt: Tr.t("develop.image.alt", { name: Store.project?.name ?? "" })

        WallpaperFrame {
            visible: Sharing.framing && view.ready
            anchors.fill: parent
        }
    }
}
