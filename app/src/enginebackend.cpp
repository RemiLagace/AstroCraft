#include "enginebackend.h"
#include "backup.h"

#include <astrocraft.h>

#include <QDir>
#include <QGuiApplication>
#include <QJsonDocument>
#include <QJsonObject>
#include <QStandardPaths>

#include <memory>

#ifdef Q_OS_IOS
void iosMarkBackup(const QMap<QString, bool> &folders); // device_ios.mm
#endif

namespace {

QString homeFolder()
{
    const QString chosen = qEnvironmentVariable("ASTROCRAFT_HOME");
    if (!chosen.isEmpty())
        return chosen;
#if defined(Q_OS_ANDROID) || defined(Q_OS_IOS)
    return QStandardPaths::writableLocation(QStandardPaths::AppDataLocation) + QStringLiteral("/projets");
#else
    return QDir::homePath() + QStringLiteral("/AstroCraft");
#endif
}

/// Le moteur lit les langues dans un dossier : elles y sont recopiées depuis le programme.
QString localeFolder()
{
    const QString folder = QStandardPaths::writableLocation(QStandardPaths::CacheLocation) + QStringLiteral("/locales");
    QDir().mkpath(folder);
    const QDir inside(QStringLiteral(":/locales"));
    const auto names = inside.entryList(QDir::Files);
    for (const QString &name : names) {
        QFile in(inside.filePath(name));
        QFile out(folder + u'/' + name);
        if (in.open(QIODevice::ReadOnly) && out.open(QIODevice::WriteOnly))
            out.write(in.readAll());
    }
    return folder;
}

Reply ask(const Request &request)
{
    const QByteArray path = "/api/" + request.path.toUtf8();
    const auto *body = reinterpret_cast<const uint8_t *>(request.body.constData());
    AcReply *raw = ac_request(request.method.constData(), path.constData(), body, size_t(request.body.size()));
    Reply out;
    if (!raw)
        return out;
    out.status = raw->status;
    out.type = raw->type;
    out.data = QByteArray(reinterpret_cast<const char *>(raw->data), qsizetype(raw->size));
    const QVariantMap headers = QJsonDocument::fromJson(QByteArray(raw->headers)).object().toVariantMap();
    for (auto it = headers.cbegin(); it != headers.cend(); ++it)
        out.headers.insert(it.key().toLower(), it.value());
    ac_free(raw);
    return out;
}

} // namespace

EngineBackend::EngineBackend(QObject *parent) : Backend(parent)
{
    m_commands.setMaxThreadCount(12);
    m_pictures.setMaxThreadCount(qBound(2, QThread::idealThreadCount() / 2, 6));
    const QString home = homeFolder();
    QDir().mkpath(home);
#ifdef Q_OS_IOS
    // « Fichiers » ne montre le dossier d'une application que s'il contient quelque chose
    const QString documents = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
    QDir().mkpath(documents + QStringLiteral("/FITS"));
    // iOS sauvegarde quand l'appareil est verrouillé : marquer en quittant l'écran suffit pour ce qui a changé entre-temps
    const auto mark = [home, documents] { iosMarkBackup(backupMarks(home, documents)); };
    mark();
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, this, [mark](Qt::ApplicationState state) {
        if (state != Qt::ApplicationActive)
            mark();
    });
#endif
    ac_start(home.toUtf8().constData(), localeFolder().toUtf8().constData());
}

EngineBackend::~EngineBackend()
{
    // Les calculs en cours finissent d'abord : leur réponse va à m_courier, détruit en dernier
    m_pictures.clear();
    m_commands.clear();
    ac_stop();
    m_pictures.waitForDone();
    m_commands.waitForDone();
}

void EngineBackend::send(const Request &request, QObject *owner, Done done)
{
    const auto reply = std::make_shared<Reply>();
    m_courier.run(request.background ? m_pictures : m_commands, owner, request.background,
                  [request, reply] { *reply = ask(request); }, [reply, done = std::move(done)] { done(*reply); });
}
