#include "picture.h"

#include "backend.h"

#include <QCache>
#include <QQuickWindow>
#include <QSGImageNode>

namespace {
/// Vignettes déjà décodées : revenir en arrière dans la grille ne redemande rien.
QCache<QString, QImage> &cache()
{
    static QCache<QString, QImage> images(96 * 1024); // en Kio
    return images;
}
}

Picture::Picture(QQuickItem *parent) : QQuickItem(parent) { setFlag(ItemHasContents); }

void Picture::setSource(const QString &source)
{
    if (m_source == source)
        return;
    m_source = source;
    emit sourceChanged();
    setBroken(false);
    load();
}

void Picture::load()
{
    if (m_source.isEmpty()) {
        show({});
        return;
    }
    if (const QImage *known = cache().object(m_source)) {
        show(*known);
        return;
    }
    const QString wanted = m_source;
    const auto decode = [this, wanted](const QByteArray &data) {
        decodeImage(data, false, this, [this, wanted](const QImage &image) {
            if (!image.isNull())
                cache().insert(wanted, new QImage(image), int(image.sizeInBytes() / 1024));
            if (wanted != m_source)
                return;
            setBroken(image.isNull());
            show(image);
        });
    };
    if (m_source.startsWith(QLatin1String("data:"))) {
        const auto comma = m_source.indexOf(u',');
        decode(QByteArray::fromBase64(QStringView(m_source).mid(comma + 1).toLatin1()));
        return;
    }
    Backend::instance()->send({ .path = m_source, .background = true }, this, [this, wanted, decode](const Reply &reply) {
        if (wanted != m_source)
            return;
        if (reply.ok())
            decode(reply.data);
        else
            setBroken(true);
    });
}

void Picture::setImage(const QImage &image)
{
    if (m_image.cacheKey() != image.cacheKey())
        show(image);
}

void Picture::show(const QImage &image)
{
    m_image = image;
    m_drawn = m_night && !image.isNull() ? redOnly(image) : image;
    m_fresh = true;
    emit imageChanged();
    update();
}

void Picture::setNight(bool night)
{
    if (m_night == night)
        return;
    m_night = night;
    emit nightChanged();
    m_drawn = m_night && !m_image.isNull() ? redOnly(m_image) : m_image;
    m_fresh = true;
    update();
}

void Picture::setCover(bool cover)
{
    if (m_cover == cover)
        return;
    m_cover = cover;
    emit coverChanged();
    update();
}

void Picture::setBroken(bool broken)
{
    if (m_broken == broken)
        return;
    m_broken = broken;
    emit brokenChanged();
}

void Picture::geometryChange(const QRectF &now, const QRectF &before)
{
    QQuickItem::geometryChange(now, before);
    update();
}

QSGNode *Picture::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
{
    auto *node = static_cast<QSGImageNode *>(old);
    if (m_drawn.isNull() || width() <= 0 || height() <= 0) {
        delete node;
        return nullptr;
    }
    if (!node) {
        node = window()->createImageNode();
        node->setOwnsTexture(true);
        node->setFiltering(QSGTexture::Linear);
        node->setMipmapFiltering(QSGTexture::Linear);
        m_fresh = true;
    }
    if (m_fresh) {
        node->setTexture(window()->createTextureFromImage(m_drawn, QQuickWindow::TextureHasMipmaps));
        m_fresh = false;
    }
    const QSizeF whole = m_drawn.size();
    const QSizeF fitted = whole.scaled(size(), m_cover ? Qt::KeepAspectRatioByExpanding : Qt::KeepAspectRatio);
    if (m_cover) {
        // Seulement la partie visible de l'image, pour ne jamais déborder
        const QSizeF part(width() / fitted.width() * whole.width(), height() / fitted.height() * whole.height());
        node->setRect(boundingRect());
        node->setSourceRect((whole.width() - part.width()) / 2, (whole.height() - part.height()) / 2, part.width(), part.height());
    } else {
        node->setRect((width() - fitted.width()) / 2, (height() - fitted.height()) / 2, fitted.width(), fitted.height());
        node->setSourceRect(QRectF(QPointF(), whole));
    }
    return node;
}
