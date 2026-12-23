pragma Singleton
import QtQuick

// Textes et nombres dans la langue choisie. Lire `Texts.language` relie chaque phrase à la langue :
// elle change à l'écran sans redémarrer.
QtObject {
    readonly property string language: Texts.language

    /// Passer la langue en paramètre suffit pour que la phrase se remette à jour avec elle.
    function follow(_) { return Texts }

    function t(key, params) { return follow(language).text(key, params ?? {}) }
    function tn(key, n, params) { return follow(language).plural(key, n, params ?? {}) }
    function has(key) { return follow(language).has(key) }
    /// Premier texte qui existe : un texte nouveau peut manquer dans une langue.
    function first(keys) { return t(keys.find(k => has(k)) ?? keys[keys.length - 1]) }
    /// Traduit un code reçu du moteur ; un code inconnu reste lisible.
    function label(prefix, code) {
        const key = prefix + "." + code
        return has(key) ? t(key) : String(code ?? "")
    }
    function num(value, digits) { return follow(language).number(value, digits ?? 0) }
    function signed(value) { return (value > 0 ? "+" : "") + minus(num(value)) }
    function minus(text) { return text.replace("-", "−") }
    function percent(part) { return follow(language).percent(part) }
    function list(items) { return follow(language).list(items.map(String)) }
    function date(value, withTime) { return follow(language).date(value, withTime ?? true) }
    function clock(msecs) { return follow(language).clock(msecs) }
    function filterLong(name) { return label("filter", name) }

    function duration(seconds) {
        const s = Math.round(seconds || 0)
        if (s < 90)
            return follow(language).unit(s, "second")
        const minutes = Math.round(s / 60)
        if (minutes < 60)
            return follow(language).unit(minutes, "minute")
        const rest = minutes % 60
        return follow(language).unit(Math.floor(minutes / 60), "hour") + (rest ? " " + follow(language).unit(rest, "minute") : "")
    }
    function exposure(s) { return follow(language).unit(s, "second", s < 10 ? 2 : 0) }
    function bytes(n) {
        if (n < 1e6)
            return follow(language).unit(Math.max(1, Math.round(n / 1e3)), "kilobyte")
        return n < 1e9 ? follow(language).unit(n / 1e6, "megabyte", n < 1e7 ? 1 : 0) : follow(language).unit(n / 1e9, "gigabyte", 1)
    }
    function optics(value) { return value ? t("unit.percent", { n: Math.round(value) }) : t("value.none") }
    /// Étape d'une tâche, avec le nom complet du filtre.
    function step(s) {
        const params = Object.assign({}, s.params)
        if (params.filter)
            params.filter = filterLong(params.filter)
        return t("step." + s.code, params)
    }
    /// Nom d'un objet du ciel : {fr, en}
    function named(names, id) { return names?.[language] || names?.en || names?.fr || id }
}
