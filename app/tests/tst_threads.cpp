// Fonctions JavaScript et calculs simultanés : rien ne doit quitter le fil de l'interface.
#include "api.h"
#include "enginebackend.h"

#include <QBuffer>
#include <QJSEngine>
#include <QTest>
#include <QThread>

#include <atomic>
#include <memory>

using namespace Qt::StringLiterals;

/// Comme une QJSValue, ne supporte pas un autre fil que celui de l'interface ; mais ici, l'erreur est comptée.
struct Homebody {
    static inline std::atomic_int strays = 0;
    static void check() { strays += QThread::currentThread() != qApp->thread(); }
    Homebody() = default;
    Homebody(const Homebody &) { check(); }
    Homebody(Homebody &&) noexcept { check(); }
    Homebody &operator=(const Homebody &) = delete;
    ~Homebody() { check(); }
};

class Threads : public QObject {
    Q_OBJECT

private slots:
    void initTestCase() { m_backend = new EngineBackend(this); }
    void cleanup()
    {
        delete m_backend; // aussi pendant des calculs, selon le test
        m_backend = new EngineBackend(this);
    }

    void la_reponse_ne_quitte_jamais_le_fil_de_l_interface()
    {
        Homebody::strays = 0;
        int answers = 0;
        QObject owner;
        const Homebody homebody;
        for (int i = 0; i < 50; ++i) {
            m_backend->send({ .path = u"settings"_s, .background = i % 2 == 1 }, &owner, [homebody, &answers](const Reply &) { ++answers; });
            decodeImage("pas une image", false, &owner, [homebody, &answers](const QImage &) { ++answers; });
        }
        QTRY_COMPARE(answers, 100);
        QCOMPARE(int(Homebody::strays), 0);
    }

    void des_centaines_de_reponses_reviennent_au_javascript()
    {
        QJSEngine engine;
        engine.globalObject().setProperty(u"seen"_s, 0);
        Api api;
        for (int i = 0; i < 800; ++i) {
            // Une fonction neuve à chaque demande, et du JavaScript en marche pendant les calculs
            api.call(u"GET"_s, u"settings"_s, {}, engine.evaluate(u"(function(status, text) { if (status === 200 && JSON.parse(text)) seen++ })"_s));
            engine.evaluate(u"for (let i = 0, a = []; i < 40; i++) a.push({ i: String(i) })"_s);
            if (i % 20 == 0)
                QCoreApplication::processEvents();
            if (i % 200 == 0)
                engine.collectGarbage();
        }
        QTRY_COMPARE_WITH_TIMEOUT(engine.globalObject().property(u"seen"_s).toInt(), 800, 20000);
    }

    void un_demandeur_disparu_n_est_jamais_rappele()
    {
        QJSEngine engine;
        engine.globalObject().setProperty(u"alive"_s, 0);
        engine.globalObject().setProperty(u"dead"_s, 0);
        const QJSValue alive = engine.evaluate(u"(function() { alive++ })"_s), dead = engine.evaluate(u"(function() { dead++ })"_s);
        std::vector<std::unique_ptr<Api>> owners;
        for (int i = 0; i < 400; ++i) {
            owners.push_back(std::make_unique<Api>());
            owners.back()->call(u"POST"_s, u"projects/essai/preview"_s, u"{}"_s, i % 2 ? alive : dead);
            if (i % 10 == 0)
                QCoreApplication::processEvents();
            if (i % 2 == 0)
                owners.back().reset(); // le calcul est parti, ou attend son tour
        }
        QTRY_COMPARE_WITH_TIMEOUT(engine.globalObject().property(u"alive"_s).toInt(), 200, 30000);
        QCOMPARE(engine.globalObject().property(u"dead"_s).toInt(), 0);
    }

    void le_moteur_peut_s_arreter_avec_des_demandes_en_cours()
    {
        QJSEngine engine;
        Api api;
        for (int round = 0; round < 10; ++round) {
            for (int i = 0; i < 60; ++i)
                api.call(u"POST"_s, u"projects/essai/preview"_s, u"{}"_s, engine.evaluate(u"(function() {})"_s));
            QThread::msleep(5);
            delete m_backend;
            m_backend = new EngineBackend(this);
        }
        QCoreApplication::processEvents();
    }

    void decoder_une_image_suit_la_meme_regle()
    {
        QByteArray png;
        QBuffer buffer(&png);
        QImage image(64, 64, QImage::Format_RGB32);
        image.fill(Qt::white);
        image.save(&buffer, "PNG");
        QJSEngine engine;
        engine.globalObject().setProperty(u"seen"_s, 0);
        int late = 0;
        QObject kept;
        for (int i = 0; i < 500; ++i) {
            const QJSValue seen = engine.evaluate(u"(function() { seen++ })"_s);
            decodeImage(png, i % 2, &kept, [seen](const QImage &) { seen.call(); });
            auto gone = std::make_unique<QObject>();
            decodeImage(png, false, gone.get(), [seen, &late](const QImage &) { ++late; });
        }
        QTRY_COMPARE_WITH_TIMEOUT(engine.globalObject().property(u"seen"_s).toInt(), 500, 20000);
        QCOMPARE(late, 0);
    }

private:
    EngineBackend *m_backend = nullptr;
};

QTEST_GUILESS_MAIN(Threads)
#include "tst_threads.moc"
