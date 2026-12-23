// Ce que l'interface QML demande au moteur et au système.
#pragma once

#include <QJSValue>
#include <QObject>
#include <QUrl>
#include <QtQmlIntegration>

class Api : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
public:
    using QObject::QObject;

    /// `done(statut, texte)`
    Q_INVOKABLE void call(const QString &method, const QString &path, const QString &body, const QJSValue &done);
    /// Envoie un fichier tel quel. `done(statut, texte)`
    Q_INVOKABLE void upload(const QString &path, const QUrl &file, const QJSValue &done);
    /// Enregistre une réponse dans un fichier. `done(réussi)`
    Q_INVOKABLE void save(const QString &path, const QUrl &target, const QJSValue &done);
    /// Ouvre un fichier ou un dossier avec le programme habituel du système.
    Q_INVOKABLE bool open(const QString &path) const;
    Q_INVOKABLE QUrl suggested(const QString &name) const;
};
