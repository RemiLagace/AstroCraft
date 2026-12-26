// AstroCraft : interface native.
#include "enginebackend.h"
#include "truewheel.h"

#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQuickStyle>
#include <QStyleHints>

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    QGuiApplication::setOrganizationName(QStringLiteral("AstroCraft"));
    QGuiApplication::setApplicationName(QStringLiteral("AstroCraft"));
    QGuiApplication::setDesktopFileName(QStringLiteral("astrocraft"));
    QGuiApplication::setWindowIcon(QIcon(QStringLiteral(":/icon.svg")));
    QQuickStyle::setStyle(QStringLiteral("Basic"));
    // Toujours sombre : barre d'état du téléphone et dialogues du système compris
    QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Dark);

    new TrueWheel(&app);
    new EngineBackend(&app);
    QQmlApplicationEngine engine;
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); },
                     Qt::QueuedConnection);
    engine.loadFromModule("AstroCraft", "Main");
    return QGuiApplication::exec();
}
