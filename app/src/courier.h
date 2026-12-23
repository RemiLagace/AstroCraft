// Travail hors du fil de l'interface, et retour sur ce fil.
#pragma once

#include <QHash>
#include <QObject>

#include <functional>

class QThreadPool;

/// `done` peut contenir une fonction JavaScript (QJSValue), qui ne se copie et ne se détruit que sur le fil
/// de l'interface : il reste donc ici, et le calcul n'emporte qu'un numéro et un drapeau.
/// Le résultat passe par un objet partagé, écrit par `work` puis lu par `done`.
/// À détruire après la fin de `pool` : un calcul encore en cours lui écrirait.
class Courier : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;

    /// `done` n'est pas appelé si `owner` a disparu ; avec `skippable`, le calcul est alors sauté aussi.
    void run(QThreadPool &pool, QObject *owner, bool skippable, std::function<void()> work, std::function<void()> done);
    qsizetype waiting() const { return m_waiting.size(); }

private:
    struct Entry {
        std::function<void()> done;
        QMetaObject::Connection watch;
    };
    void finish(quint64 id);

    QHash<quint64, Entry> m_waiting; // touché seulement par le fil de l'interface
    quint64 m_last = 0;
};
