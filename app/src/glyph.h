#pragma once

#include <QColor>
#include <QQmlEngine>
#include <QQuickPaintedItem>

/// Icône au trait, dessinée une fois puis gardée en texture. Plus légère qu'une Shape pour des centaines
/// de vignettes, et bien découpée par les listes même sans carte graphique.
class Glyph : public QQuickPaintedItem {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QString path MEMBER m_path NOTIFY changed) // tracé SVG, dans un carré de 24
    Q_PROPERTY(QColor color MEMBER m_color NOTIFY changed)
    Q_PROPERTY(qreal stroke MEMBER m_stroke NOTIFY changed)

public:
    explicit Glyph(QQuickItem *parent = nullptr);
    void paint(QPainter *painter) override;

signals:
    void changed();

private:
    QString m_path;
    QColor m_color;
    qreal m_stroke = 1.6;
};
