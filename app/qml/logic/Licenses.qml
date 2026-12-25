pragma Singleton
import QtQuick

// Licences rassemblées par packaging/notices.py et gardées dans le programme.
QtObject {
    /// [{name, version, license, url, notice, texts}] ; AstroCraft est le premier.
    function list() { return JSON.parse(Texts.license("list.json")) }

    /// Paragraphes d'une licence. Une ligne coupée à 80 lettres est recollée à la précédente : sur un
    /// téléphone, elle se couperait deux fois. Un titre centré, une puce ou un droit d'auteur reste à part.
    function paragraphs(text) {
        const apart = /^\s*(copyright|[*-]|\(?\w{1,3}[.)] )|^ {13}/i
        return text.split(/\n\s*\n/).filter(p => p.trim()).map(p => {
            const out = []
            let last = ""
            for (const line of p.split("\n").filter(l => l.trim())) {
                if (last.length > 40 && !/^\s*copyright/i.test(last) && !apart.test(line))
                    out.push(out.pop() + " " + line.trim())
                else
                    out.push(line.replace(/\s+$/, "").replace(/^ {1,12}(?=\S)/, ""))
                last = line
            }
            return out.join("\n")
        })
    }

    /// Tout ce qu'il faut lire pour un logiciel, dans l'ordre.
    function full(item) {
        const out = item.notice ? [item.notice] : []
        for (const name of item.texts)
            out.push(...paragraphs(Texts.license("texts/" + name)))
        return out
    }
}
