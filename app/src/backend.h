// Accès au moteur d'AstroCraft, selon le contrat de docs/API.md. Deux moyens : HTTP ou bibliothèque.
#pragma once

#include <QByteArray>
#include <QImage>
#include <QObject>
#include <QVariantMap>
#include <functional>

struct Request {
    QByteArray method = "GET";
    QString path; // sans « /api/ » au début
    QByteArray body = {};
    QByteArray type = "application/json";
    bool background = false; // vignette : passe après les commandes et l'aperçu
};

struct Reply {
    int status = 0; // 0 : aucune réponse
    QByteArray type = {};
    QByteArray data = {};
    QVariantMap headers = {};
    bool ok() const { return status >= 200 && status < 300; }
};

class Backend : public QObject {
    Q_OBJECT
public:
    using Done = std::function<void(const Reply &)>;

    /// Ne bloque jamais. `done` est appelé dans le fil de l'interface, sauf si `owner` a disparu.
    virtual void send(const Request &request, QObject *owner, Done done) = 0;

    /// Celui que le programme a créé au démarrage : il n'y en a qu'un.
    static Backend *instance();

protected:
    explicit Backend(QObject *parent);
    ~Backend() override;
};

/// Décode une image hors du fil de l'interface. `night` : tout en rouge.
void decodeImage(const QByteArray &data, bool night, QObject *owner, std::function<void(const QImage &)> done);

/// La luminosité passe dans le seul canal rouge, assombrie : voir #night dans web/js/app.js.
QImage redOnly(const QImage &image);
