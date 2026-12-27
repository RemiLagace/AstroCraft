// Aperçu et loupe : une demande à la fois, et seule la dernière compte.
#pragma once

#include <QImage>
#include <QObject>
#include <QVariantMap>
#include <QtQmlIntegration>

class LatestImage : public QObject {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QImage image READ image NOTIFY imageChanged) // la dernière reçue
    Q_PROPERTY(QString body READ body NOTIFY imageChanged) // la demande de cette image
public:
    using QObject::QObject;

    bool busy() const { return m_busy; }
    QImage image() const { return m_image; }
    QString body() const { return m_body; }

    /// Pendant un calcul, une nouvelle demande remplace celle qui attendait.
    Q_INVOKABLE void ask(const QString &path, const QString &body);
    /// Oublie la dernière réponse : la même demande sera refaite.
    Q_INVOKABLE void forget();
    /// Oublie aussi l'image, quand on change de projet.
    Q_INVOKABLE void clear();

signals:
    void busyChanged();
    void imageChanged();
    /// `last` : aucune autre demande n'attend.
    void done(const QVariantMap &headers, bool last);
    /// La demande est la même que la dernière réponse : rien à recalculer.
    void same();
    void failed(int status, const QString &text);

private:
    struct Order {
        QString path;
        QString body;
        bool operator==(const Order &) const = default;
    };
    void start(const Order &order);
    void finish();
    void setBusy(bool busy);

    Order m_shown, m_waiting;
    QImage m_image;
    QString m_body;
    int m_generation = 0;
    bool m_busy = false;
};
