import QtQuick
import AstroCraft

// Barres du système (Android 11 ou plus, iOS) : leur place est réservée une seule fois.
Project {
    id: test
    name: "Marges"
    when: windowShown
    property var win: null

    Component { id: main; Main { } }

    function open(width, height) {
        win = createTemporaryObject(main, null)
        win.width = width
        win.height = height
        win.SafeArea.additionalMargins.top = 30
        win.SafeArea.additionalMargins.bottom = 20
        tryCompare(win.contentItem, "width", width)
        wait(50)
        return Array.from(win.contentItem.children).find(c => c.columns === 2)
    }
    function high(item) { return item.mapToItem(null, 0, 0).y }

    function test_debout() {
        const shown = Array.from(open(360, 740).children).filter(c => c.visible)
        const head = shown[0], tabs = shown[shown.length - 1]
        compare(high(head), 0)
        compare(head.height, 56 + 30)
        compare(high(tabs) + tabs.height, 740)
        compare(tabs.height, 58 + 20)
    }
    function test_couche() {
        const frame = open(740, 360)
        verify(Theme.rail)
        const [rail, page] = Array.from(frame.children).filter(c => c.visible)
        compare(high(rail), 30)
        compare(high(rail) + rail.height, 360)
        compare(rail.safeBottom, 20)
        compare(high(page), 30)
        compare(high(page) + page.height, 340)
    }
}
