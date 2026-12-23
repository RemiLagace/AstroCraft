// Moteur Rust dans le même processus : rust/bridge/include/astrocraft.h.
#pragma once

#include "backend.h"
#include "courier.h"

#include <QThreadPool>

class EngineBackend : public Backend {
    Q_OBJECT
public:
    explicit EngineBackend(QObject *parent);
    ~EngineBackend() override;
    void send(const Request &request, QObject *owner, Done done) override;

private:
    Courier m_courier; // déclaré avant les fils de calcul : détruit après eux
    QThreadPool m_commands; // une recherche dans les archives peut durer une minute
    QThreadPool m_pictures; // les vignettes ne retardent jamais une commande
};
