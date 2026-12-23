#include "courier.h"

#include <QThread>
#include <QThreadPool>

#include <atomic>
#include <memory>

void Courier::run(QThreadPool &pool, QObject *owner, bool skippable, std::function<void()> work, std::function<void()> done)
{
    Q_ASSERT(owner && QThread::currentThread() == thread());
    const quint64 id = ++m_last;
    const auto gone = std::make_shared<std::atomic_bool>(false);
    const auto watch = connect(owner, &QObject::destroyed, this, [this, id, gone] {
        *gone = true;
        m_waiting.remove(id);
    });
    m_waiting.insert(id, { std::move(done), watch });
    pool.start([this, id, gone, skippable, work = std::move(work)] {
        if (skippable && *gone)
            return;
        work();
        QMetaObject::invokeMethod(this, [this, id] { finish(id); }, Qt::QueuedConnection);
    });
}

void Courier::finish(quint64 id)
{
    const Entry entry = m_waiting.take(id);
    if (!entry.done) // le demandeur a disparu entre-temps
        return;
    disconnect(entry.watch);
    entry.done();
}
