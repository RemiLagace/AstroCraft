pragma Singleton
import QtQuick

// Demandes au moteur, en promesses. Une erreur porte un code, traduit au moment de l'affichage.
QtObject {
    function parse(status, text) {
        if (status >= 200 && status < 300)
            return { ok: true, value: text === "" ? null : JSON.parse(text) }
        return { ok: false, error: failure(status, text) }
    }
    function failure(status, text) {
        if (!status)
            return { code: "offline", params: {} }
        try {
            const error = JSON.parse(text).error
            if (error?.code)
                return { code: error.code, params: error.params || {} }
        } catch (e) { /* réponse sans JSON */ }
        return { code: "unexpected", params: { detail: String(status) } }
    }
    function send(method, path, body) {
        return new Promise((resolve, reject) => {
            const text = method === "GET" ? "" : JSON.stringify(body ?? {})
            Api.call(method, path, text, (status, answer) => {
                const got = parse(status, answer)
                if (got.ok)
                    resolve(got.value)
                else
                    reject(got.error)
            })
        })
    }
    function get(path) { return send("GET", path) }
    function post(path, body) { return send("POST", path, body) }
    function patch(path, body) { return send("PATCH", path, body) }
    function put(path, body) { return send("PUT", path, body) }
    function del(path, body) { return send("DELETE", path, body) }
    function upload(path, file) {
        return new Promise((resolve, reject) => Api.upload(path, file, (status, answer) => {
            const got = parse(status, answer)
            if (got.ok)
                resolve(got.value)
            else
                reject(got.error)
        }))
    }

    function errorText(error) {
        const code = error?.code
        if (!code) {
            console.warn(error, error?.stack ?? "")
            return Tr.t("err.unexpected", { detail: String(error?.message ?? error) })
        }
        const params = Object.assign({ detail: "" }, error.params)
        if (params.port) // un numéro de port n'est pas une quantité
            params.port = String(params.port)
        return Tr.has("err." + code) ? Tr.t("err." + code, params) : Tr.t("err.unknown", { code: code })
    }
    /// Affiche l'erreur s'il y en a une ; la promesse rend alors `undefined`.
    function attempt(promise) {
        return promise.catch(e => {
            Ui.toast(errorText(e), { error: true })
            return undefined
        })
    }
}
