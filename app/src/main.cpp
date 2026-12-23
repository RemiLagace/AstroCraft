// AstroCraft : interface native.
#include "httpbackend.h"
#include "truewheel.h"
#ifdef ASTROCRAFT_ENGINE
#include "enginebackend.h"
#endif

#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQuickStyle>
#include <QStyleHints>

namespace {
/// ASTROCRAFT_URL, sinon le moteur intégré, sinon le serveur Python à son adresse habituelle.
void startBackend(QObject *parent)
{
    const QString url = qEnvironmentVariable("ASTROCRAFT_URL");
#ifdef ASTROCRAFT_ENGINE
    if (url.isEmpty()) {
        new EngineBackend(parent);
        return;
    }
#endif
    new HttpBackend(QUrl(url.isEmpty() ? QStringLiteral("http://127.0.0.1:8642") : url), parent);
}
}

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
    startBackend(&app);
    QQmlApplicationEngine engine;
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); },
                     Qt::QueuedConnection);
    engine.loadFromModule("AstroCraft", "Main");
    return QGuiApplication::exec();
}
