// Sous Wayland, Qt prend certaines souris (Logitech G502 X) pour un pavé tactile : leur molette ferait
// défiler par petits morceaux. Leurs signaux sont renvoyés comme ceux d'une souris.
#pragma once

#include <QObject>

class TrueWheel : public QObject {
    Q_OBJECT
public:
    /// À créer une fois, avec l'application.
    explicit TrueWheel(QObject *parent);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;
};
