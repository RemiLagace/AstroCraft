import QtQuick

// Fait défiler `view` pour que la commande choisie au clavier reste visible.
Item {
    id: follower
    required property Flickable view
    readonly property Item focused: Window.activeFocusItem

    onFocusedChanged: {
        for (let item = focused; item; item = item.parent) {
            if (item === view.contentItem) {
                show()
                return
            }
        }
    }

    function show() {
        if (focused.height > view.height)
            return
        const y = focused.mapToItem(view.contentItem, 0, 0).y
        const most = Math.max(0, view.contentHeight - view.height)
        if (y < view.contentY + 12)
            view.contentY = Math.max(0, y - 12)
        else if (y + focused.height > view.contentY + view.height - 12)
            view.contentY = Math.min(most, y + focused.height - view.height + 12)
    }
}
