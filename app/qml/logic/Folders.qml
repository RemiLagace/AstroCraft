pragma Singleton
import QtQuick

// Projets nommés d'après leur dossier.
QtObject {
    property string autoNamed: "" // projet dont le nom vient du dossier : celui de l'objet serait plus parlant

    /// « sh_2_124_6552d34ff26a… » devient « sh 2 124 »
    function niceName(path) {
        const parts = path.split(/[\\/]/).filter(Boolean)
        return (parts[parts.length - 1] ?? "").replace(/[_\s-]*[0-9a-f]{16,}$/i, "").replace(/[_\s]+/g, " ").trim()
    }
    /// Le nom écrit par le télescope dans les photos vaut mieux que celui du dossier.
    function nameFromObject() {
        if (!Store.project || autoNamed !== Store.project.id)
            return
        autoNamed = ""
        Net.attempt(Store.framesOnce()).then(frames => {
            const names = (frames ?? []).filter(f => f.kind === "light" && f.object).map(f => f.object)
            if (names.length && names.every(n => n === names[0]))
                Net.attempt(Store.patchProject({ name: names[0] }))
        })
    }
}
