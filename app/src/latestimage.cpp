#include "latestimage.h"

#include "backend.h"

void LatestImage::ask(const QString &path, const QString &body)
{
    const Order order { path, body };
    if (m_busy) {
        m_waiting = order;
        return;
    }
    if (order == m_shown)
        emit same();
    else
        start(order);
}

void LatestImage::forget()
{
    m_shown = {};
    ++m_generation;
}

void LatestImage::clear()
{
    forget();
    m_waiting = {};
    m_image = {};
    m_body.clear();
    emit imageChanged();
}

void LatestImage::start(const Order &order)
{
    setBusy(true);
    const int generation = m_generation;
    const Request request { .method = "POST", .path = order.path, .body = order.body.toUtf8() };
    Backend::instance()->send(request, this, [this, order, generation](const Reply &reply) {
        if (!reply.ok()) {
            m_shown = {};
            emit failed(reply.status, QString::fromUtf8(reply.data));
            finish();
            return;
        }
        decodeImage(reply.data, false, this, [this, order, generation, headers = reply.headers](const QImage &image) {
            if (generation == m_generation) {
                m_shown = order;
                m_image = image;
                m_body = order.body;
                emit imageChanged();
                emit done(headers, m_waiting.path.isEmpty() || m_waiting == order);
            }
            finish();
        });
    });
}

void LatestImage::finish()
{
    const Order next = std::exchange(m_waiting, {});
    if (!next.path.isEmpty() && next != m_shown)
        start(next);
    else
        setBusy(false);
}

void LatestImage::setBusy(bool busy)
{
    if (m_busy == busy)
        return;
    m_busy = busy;
    emit busyChanged();
}
