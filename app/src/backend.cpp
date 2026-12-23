#include "backend.h"

#include "courier.h"

#include <QCoreApplication>
#include <QPointer>
#include <QThreadPool>

#include <memory>

namespace {
Backend *current = nullptr;
}

Backend::Backend(QObject *parent) : QObject(parent) { current = this; }

Backend::~Backend()
{
    if (current == this)
        current = nullptr;
}

Backend *Backend::instance() { return current; }

QImage redOnly(const QImage &image)
{
    QImage out = image.convertToFormat(QImage::Format_RGB32);
    for (int y = 0; y < out.height(); ++y) {
        auto *line = reinterpret_cast<QRgb *>(out.scanLine(y));
        for (int x = 0; x < out.width(); ++x) {
            const QRgb c = line[x];
            line[x] = qRgb((qRed(c) * 266 + qGreen(c) * 532 + qBlue(c) * 123) >> 10, 0, 0);
        }
    }
    return out;
}

void decodeImage(const QByteArray &data, bool night, QObject *owner, std::function<void(const QImage &)> done)
{
    // Enfant de l'application, qui attend la fin des calculs avant de détruire ses enfants
    static QPointer<Courier> courier;
    if (!courier)
        courier = new Courier(qApp);
    const auto image = std::make_shared<QImage>();
    courier->run(*QThreadPool::globalInstance(), owner, true, [data, night, image] {
        *image = QImage::fromData(data);
        if (night && !image->isNull())
            *image = redOnly(*image);
    }, [image, done = std::move(done)] { done(*image); });
}
