#include "truewheel.h"

#include <QGuiApplication>
#include <QPointingDevice>
#include <QWheelEvent>
#include <QWindow>

TrueWheel::TrueWheel(QObject *parent) : QObject(parent)
{
    // Avec X11, un vrai pavé n'annonce pas non plus ses gestes : impossible à distinguer
    if (QGuiApplication::platformName() != QLatin1String("xcb"))
        qGuiApp->installEventFilter(this);
}

bool TrueWheel::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() != QEvent::Wheel || !watched->isWindowType())
        return false;
    const auto *wheel = static_cast<QWheelEvent *>(event);
    // Un vrai pavé annonce le début et la fin de chaque geste ; une molette, jamais
    if (wheel->deviceType() != QInputDevice::DeviceType::TouchPad || wheel->phase() != Qt::NoScrollPhase)
        return false;
    static const QPointingDevice mouse(QStringLiteral("wheel"), 1, QInputDevice::DeviceType::Mouse, QPointingDevice::PointerType::Generic,
                                       QInputDevice::Capability::Position | QInputDevice::Capability::Scroll, 1, 3);
    QWheelEvent copy(wheel->position(), wheel->globalPosition(), {}, wheel->angleDelta(), wheel->buttons(), wheel->modifiers(),
                     wheel->phase(), wheel->inverted(), wheel->source(), &mouse);
    copy.setTimestamp(wheel->timestamp());
    QCoreApplication::sendEvent(watched, &copy);
    event->setAccepted(copy.isAccepted());
    return true;
}
