#include "api.h"

#include "backend.h"

#include <QDesktopServices>
#include <QDir>
#include <QFile>
#include <QStandardPaths>

namespace {
void answer(const QJSValue &done, const Reply &reply)
{
    const QJSValue result = done.call({ reply.status, QString::fromUtf8(reply.data) });
    if (result.isError())
        qWarning() << result.toString() << result.property(QStringLiteral("stack")).toString();
}
}

void Api::call(const QString &method, const QString &path, const QString &body, const QJSValue &done)
{
    Backend::instance()->send({ .method = method.toLatin1(), .path = path, .body = body.toUtf8() }, this,
                              [done](const Reply &reply) { answer(done, reply); });
}

void Api::upload(const QString &path, const QUrl &file, const QJSValue &done)
{
    // Sur Android, une adresse « content:// » s'ouvre comme un fichier
    QFile in(file.isLocalFile() ? file.toLocalFile() : file.toString());
    if (!in.open(QIODevice::ReadOnly)) {
        answer(done, { .status = 404 });
        return;
    }
    const Request request { .method = "POST", .path = path, .body = in.readAll(), .type = "application/octet-stream" };
    Backend::instance()->send(request, this, [done](const Reply &reply) { answer(done, reply); });
}

void Api::save(const QString &path, const QUrl &target, const QJSValue &done)
{
    Backend::instance()->send({ .path = path }, this, [target, done](const Reply &reply) {
        QFile out(target.isLocalFile() ? target.toLocalFile() : target.toString());
        const bool saved = reply.ok() && out.open(QIODevice::WriteOnly | QIODevice::Truncate)
            && out.write(reply.data) == reply.data.size() && out.flush();
        done.call({ saved });
    });
}

bool Api::open(const QString &path) const
{
    return QFile::exists(path) && QDesktopServices::openUrl(QUrl::fromLocalFile(path));
}

QUrl Api::suggested(const QString &name) const
{
    const QDir folder(QStandardPaths::writableLocation(QStandardPaths::DownloadLocation));
    return QUrl::fromLocalFile(folder.filePath(name));
}
