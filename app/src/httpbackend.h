// Moteur joint par HTTP : le serveur Python, pour développer.
#pragma once

#include "backend.h"

#include <QNetworkAccessManager>
#include <QUrl>

class HttpBackend : public Backend {
    Q_OBJECT
public:
    HttpBackend(const QUrl &base, QObject *parent);
    void send(const Request &request, QObject *owner, Done done) override;

private:
    QUrl m_base;
    QNetworkAccessManager m_network;
};
