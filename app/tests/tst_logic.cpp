#include "enginebackend.h"
#include "truewheel.h"

#include <QAccessible>
#include <QDeadlineTimer>
#include <QGuiApplication>
#include <QPointingDevice>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickWindow>
#include <QtQuickTest>

/// Molette vue comme un « pavé tactile » : ce que Qt reçoit d'une souris précise sous Wayland, ou d'un vrai pavé.
class Touchpad : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;
    Q_INVOKABLE void turn(QQuickItem *item, int angle, int pixels, int phase)
    {
        static const QPointingDevice device(QStringLiteral("touchpad"), 77, QInputDevice::DeviceType::TouchPad,
                                            QPointingDevice::PointerType::Finger, QInputDevice::Capability::Position | QInputDevice::Capability::Scroll
                                                | QInputDevice::Capability::PixelScroll, 2, 3);
        const QPointF at = item->mapToScene(QPointF(item->width() / 2, item->height() / 2));
        // Comme Wayland et macOS : sans cette origine, Qt croit à une souris et lance un élan qui dépend du temps écoulé
        const auto source = phase == Qt::NoScrollPhase ? Qt::MouseEventNotSynthesized : Qt::MouseEventSynthesizedBySystem;
        QWheelEvent event(at, item->window()->mapToGlobal(at), QPoint(0, pixels), QPoint(0, angle), Qt::NoButton, Qt::NoModifier,
                          Qt::ScrollPhase(phase), false, source, &device);
        event.setTimestamp(QDeadlineTimer::current().deadline());
        QCoreApplication::sendEvent(item->window(), &event);
    }
};

/// Un lecteur d'écran qui commence ou finit de lire l'application.
class ScreenReader : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;
    Q_INVOKABLE void turn(bool on) { QAccessible::setActive(on); }
};

/// Le vrai chemin de l'interface, avec le moteur factice à la place du calcul.
class Setup : public QObject {
    Q_OBJECT
public slots:
    void applicationAvailable()
    {
        QCoreApplication::setOrganizationName(QStringLiteral("AstroCraft"));
        QCoreApplication::setApplicationName(QStringLiteral("AstroCraft-tests"));
        new TrueWheel(qApp);
        new EngineBackend(qApp);
    }
    void qmlEngineAvailable(QQmlEngine *engine)
    {
        engine->rootContext()->setContextProperty(QStringLiteral("touchpad"), new Touchpad(engine));
        engine->rootContext()->setContextProperty(QStringLiteral("screenReader"), new ScreenReader(engine));
    }
};

QUICK_TEST_MAIN_WITH_SETUP(logic, Setup)
#include "tst_logic.moc"
