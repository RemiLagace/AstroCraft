// Image venue du moteur, chargée et décodée hors du fil de l'interface.
#pragma once

#include <QImage>
#include <QQuickItem>

class Picture : public QQuickItem {
    Q_OBJECT
    QML_ELEMENT
    /// Chemin d'API (« projects/x/frames/y/image ») ou « data:image/…;base64,… ».
    Q_PROPERTY(QString source READ source WRITE setSource NOTIFY sourceChanged)
    /// Image déjà reçue, à la place de `source`.
    Q_PROPERTY(QImage image READ image WRITE setImage NOTIFY imageChanged)
    Q_PROPERTY(bool night READ night WRITE setNight NOTIFY nightChanged)
    Q_PROPERTY(bool cover READ cover WRITE setCover NOTIFY coverChanged)
    Q_PROPERTY(bool ready READ ready NOTIFY imageChanged)
    Q_PROPERTY(bool broken READ broken NOTIFY brokenChanged)
    Q_PROPERTY(QSize naturalSize READ naturalSize NOTIFY imageChanged)
public:
    explicit Picture(QQuickItem *parent = nullptr);

    QString source() const { return m_source; }
    void setSource(const QString &source);
    QImage image() const { return m_image; }
    void setImage(const QImage &image);
    bool night() const { return m_night; }
    void setNight(bool night);
    bool cover() const { return m_cover; }
    void setCover(bool cover);
    bool ready() const { return !m_image.isNull(); }
    bool broken() const { return m_broken; }
    QSize naturalSize() const { return m_image.size(); }

signals:
    void sourceChanged();
    void imageChanged();
    void nightChanged();
    void coverChanged();
    void brokenChanged();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void geometryChange(const QRectF &now, const QRectF &before) override;

private:
    void load();
    void show(const QImage &image);
    void setBroken(bool broken);

    QString m_source;
    QImage m_image;
    QImage m_drawn; // celle de l'écran, rougie en mode nuit
    bool m_night = false;
    bool m_cover = false;
    bool m_broken = false;
    bool m_fresh = false;
};
