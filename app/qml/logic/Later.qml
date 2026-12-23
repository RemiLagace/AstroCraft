pragma Singleton
import QtQuick

// Attentes, en promesses.
QtObject {
    id: later
    readonly property Component clock: Component { Timer { } }

    function wait(msecs) {
        return new Promise(resolve => {
            const timer = clock.createObject(later, { interval: msecs })
            timer.triggered.connect(() => {
                timer.destroy()
                resolve()
            })
            timer.start()
        })
    }
}
