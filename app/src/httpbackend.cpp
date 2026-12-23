#include "httpbackend.h"

#include <QPointer>
#include <QNetworkReply>

using namespace std::chrono_literals;

HttpBackend::HttpBackend(const QUrl &base, QObject *parent) : Backend(parent), m_base(base) { }

void HttpBackend::send(const Request &request, QObject *owner, Done done)
{
    QUrl url = m_base.resolved(QUrl(QStringLiteral("/api/") + request.path, QUrl::TolerantMode));
    QNetworkRequest call(url);
    call.setHeader(QNetworkRequest::ContentTypeHeader, request.type);
    call.setTransferTimeout(180s);
    if (request.background)
        call.setPriority(QNetworkRequest::LowPriority);
    QNetworkReply *reply = m_network.sendCustomRequest(call, request.method, request.body);
    if (owner) // une vignette sortie de l'écran n'est plus attendue
        connect(owner, &QObject::destroyed, reply, &QNetworkReply::abort);
    const QPointer<QObject> guard(owner);
    connect(reply, &QNetworkReply::finished, this, [reply, guard, done = std::move(done)] {
        reply->deleteLater();
        if (!guard)
            return;
        Reply out;
        out.status = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
        out.type = reply->header(QNetworkRequest::ContentTypeHeader).toByteArray();
        out.data = reply->readAll();
        const auto pairs = reply->rawHeaderPairs();
        for (const auto &[name, value] : pairs)
            out.headers.insert(QString::fromLatin1(name).toLower(), QString::fromLatin1(value));
        done(out);
    });
}
