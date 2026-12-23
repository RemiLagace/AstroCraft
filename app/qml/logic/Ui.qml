pragma Singleton
import QtQuick

// Messages et fenêtres, demandés de partout, montrés par la fenêtre principale.
QtObject {
    property Toasts toasts: null
    property Item root: null
    signal announced(string text)

    function toast(text, options) { toasts?.add(text, options) }
    function announce(text) { announced(text) }
    function open(component, properties) {
        const dialog = component.createObject(root, properties ?? {})
        if (!dialog)
            console.warn(component.errorString())
        dialog.open()
        return dialog
    }
}
