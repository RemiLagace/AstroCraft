pragma Singleton
import QtQuick

// Formats cochés, gardés d'un écran à l'autre.
QtObject {
    readonly property var formats: ["share", "screen", "jpeg", "png", "tiff"]
    property var chosen: ["share", "jpeg"]
    readonly property bool framing: chosen.includes("screen")

    property bool inAlbum: false // le dernier enregistrement est aussi dans la Galerie

    // Ici plutôt que dans la page : l'utilisateur peut la quitter pendant l'enregistrement
    readonly property Connections job: Connections {
        target: Store
        function onJobDone(job) {
            if (job.kind !== "export")
                return
            Sharing.inAlbum = false
            const images = job.state === "done" ? Sharing.pictures(job.result) : []
            if (Device.hasAlbum && images.length)
                Device.addToAlbum(images)
        }
    }
    readonly property Connections album: Connections {
        target: Device
        function onAlbumDone(saved) {
            Sharing.inAlbum = saved
            if (!saved)
                Ui.toast(Tr.t("err.album_failed"), { error: true })
        }
    }

    /// Ce que la Galerie sait montrer : ni TIFF, ni recette.
    function pictures(files) { return (files ?? []).map(f => f.path).filter(path => /\.(jpe?g|png)$/i.test(path)) }
    /// Dernier enregistrement d'abord ; dans chacun, les images puis leur recette.
    function ordered(files) {
        const stem = f => f.name.replace(/(-web|-\d+x\d+)?\.\w+$/, "")
        const groups = new Map() // `sort` ne garde pas l'ordre des égaux dans Qt
        files.forEach(f => groups.set(stem(f), [...(groups.get(stem(f)) ?? []), f]))
        const out = []
        groups.forEach(g => out.push(...g.filter(f => f.kind !== "recipe"), ...g.filter(f => f.kind === "recipe")))
        return out
    }
    /// À la corbeille, ou effacé là où il n'y en a pas. Rend vrai si le fichier est parti.
    function remove(file) {
        const gone = Device.hasTrash
            ? Device.moveToTrash(file.path) ? Promise.resolve() : Promise.reject({ code: "trash_file", params: { name: file.name } })
            : Net.del(Store.path("/exports/" + encodeURIComponent(file.name)))
        return Net.attempt(gone.then(() => true))
    }
    function set(format, on) { chosen = formats.filter(f => f === format ? on : chosen.includes(f)) }
    function save() {
        return Recipe.flush().then(() => Store.startJob(Net.post(Store.path("/export"), { formats: chosen, screen: Wallpaper.request() })))
    }
}
