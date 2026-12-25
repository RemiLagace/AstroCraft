pragma Singleton
import QtQuick

// Licences rassemblées par packaging/notices.py et gardées dans le programme.
QtObject {
    /// [{name, version, license, url, notice, texts}] ; AstroCraft est le premier.
    function list() { return JSON.parse(Texts.license("list.json")) }

    /// Paragraphes d'une licence. Les lignes coupées à 80 lettres sont recollées : sur un téléphone, elles
    /// se couperaient deux fois. Une ligne en retrait (titre, liste) ou un autre droit d'auteur reste à part.
    function paragraphs(text) {
        return text.split(/\n\s*\n/).filter(p => p.trim()).map(p =>
            p.replace(/\n(?=\S)(?!copyright|\*|-|\d+\.)/gi, " ").replace(/^\n+|\s+$/g, "").replace(/^ {1,3}(?=\S)/gm, ""))
    }

    /// Tout ce qu'il faut lire pour un logiciel, dans l'ordre.
    function full(item) {
        const out = item.notice ? [item.notice] : []
        for (const name of item.texts)
            out.push(...paragraphs(Texts.license("texts/" + name)))
        return out
    }
}
