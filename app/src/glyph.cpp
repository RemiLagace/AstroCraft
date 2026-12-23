#include "glyph.h"

#include <QPainter>
#include <QSvgRenderer>

using namespace Qt::StringLiterals;

Glyph::Glyph(QQuickItem *parent) : QQuickPaintedItem(parent)
{
    connect(this, &Glyph::changed, this, [this] { update(); });
}

void Glyph::paint(QPainter *painter)
{
    if (m_path.isEmpty())
        return;
    const QString svg = u"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path fill='none' stroke='%1' "
                        "stroke-width='%2' stroke-linecap='round' stroke-linejoin='round' d='%3'/></svg>"_s
                            .arg(m_color.name(), QString::number(m_stroke), m_path);
    painter->setRenderHint(QPainter::Antialiasing);
    painter->setOpacity(m_color.alphaF());
    QSvgRenderer(svg.toUtf8()).render(painter, boundingRect());
}
