// Rejoue un scénario dans la vraie interface et enregistre des captures d'écran.
//   shots scenario.txt dossier
// Une commande par ligne : size L H, shot nom, wait ms, eval js, until js, click texte, press x y,
// zoom x y l h nom (détail agrandi), drag x0 y0 x1 y1, key Ctrl+Z, hold texte / release. # : commentaire.
#include "httpbackend.h"
#ifdef ASTROCRAFT_ENGINE
#include "enginebackend.h"
#endif

#include <QDir>
#include <QElapsedTimer>
#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlComponent>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QTest>

namespace {

/// Les captures n'ont droit qu'au télescope simulé : jamais une recherche ni un vrai appareil.
template <class Base> class Safe : public Base {
public:
    using Base::Base;
    void send(const Request &request, QObject *owner, Backend::Done done) override
    {
        const bool real = request.path.endsWith(QLatin1String("rig/connect")) && !request.body.contains("simulator");
        const bool search = request.path == QLatin1String("gallery") && !request.body.contains("127.0.0.1");
        if (real || search || request.path.contains(QLatin1String("discover")))
            qFatal("vrai télescope interdit dans les captures : %s", qPrintable(request.path));
        Base::send(request, owner, std::move(done));
    }
};

int warnings = 0;
QtMessageHandler previous = nullptr;

void count(QtMsgType type, const QMessageLogContext &context, const QString &text)
{
    if (type != QtDebugMsg && type != QtInfoMsg)
        ++warnings;
    previous(type, context, text);
}

QVariant evaluate(QQmlEngine &engine, const QString &code)
{
    QQmlComponent component(&engine);
    component.setData("import QtQuick\nimport AstroCraft\nQtObject { function run() { return (" + code.toUtf8() + ") } }", QUrl());
    const QScopedPointer<QObject> object(component.create());
    if (!object) {
        qWarning() << component.errorString();
        return {};
    }
    QVariant result;
    QMetaObject::invokeMethod(object.data(), "run", Q_RETURN_ARG(QVariant, result));
    return result;
}

/// Le dernier trouvé est celui du dessus.
QQuickItem *find(QQuickItem *from, const QString &text)
{
    if (!from->isVisible() || !from->isEnabled() || from->opacity() == 0)
        return nullptr;
    QList<QQuickItem *> children = from->childItems();
    std::stable_sort(children.begin(), children.end(), [](auto *a, auto *b) { return a->z() < b->z(); });
    for (auto it = children.rbegin(); it != children.rend(); ++it)
        if (QQuickItem *found = find(*it, text))
            return found;
    for (const char *name : { "text", "label", "alt" })
        if (from->property(name).toString() == text && from->width() > 0)
            return from;
    return nullptr;
}

/// Fait défiler les listes pour que l'élément soit à l'écran.
void reveal(QQuickItem *item)
{
    for (QQuickItem *up = item->parentItem(); up; up = up->parentItem()) {
        if (!up->inherits("QQuickFlickable"))
            continue;
        for (const auto &[content, size, edge] : { std::tuple { "contentX", up->width(), item->mapToItem(up, QPointF()).x() },
                                                   std::tuple { "contentY", up->height(), item->mapToItem(up, QPointF()).y() } }) {
            const double extent = qstrcmp(content, "contentX") ? item->height() : item->width();
            if (edge < 0)
                up->setProperty(content, up->property(content).toDouble() + edge - 8);
            else if (edge + extent > size)
                up->setProperty(content, up->property(content).toDouble() + edge + extent - size + 8);
        }
    }
    QTest::qWait(50);
}

} // namespace

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    QGuiApplication::setOrganizationName(QStringLiteral("AstroCraft"));
    // Pas « AstroCraft » : sous Windows et macOS, les captures changeraient les réglages de la vraie application
    QGuiApplication::setApplicationName(QStringLiteral("AstroCraft-captures"));
    QQuickStyle::setStyle(QStringLiteral("Basic"));
    previous = qInstallMessageHandler(count);

    const QString url = qEnvironmentVariable("ASTROCRAFT_URL");
    QFile script(QString::fromLocal8Bit(argc > 1 ? argv[1] : ""));
    const QDir out(QString::fromLocal8Bit(argc > 2 ? argv[2] : "."));
    if (!script.open(QIODevice::ReadOnly))
        qFatal("scénario introuvable");
#ifdef ASTROCRAFT_ENGINE
    if (url.isEmpty())
        new Safe<EngineBackend>(&app);
    else
#endif
        new Safe<HttpBackend>(QUrl(url), &app);

    QQmlApplicationEngine engine;
    engine.loadFromModule("AstroCraft", "Main");
    auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().value(0));
    if (!window)
        return 1;

    int failures = 0;
    QPoint held;
    while (!script.atEnd()) {
        const QString line = QString::fromUtf8(script.readLine()).trimmed();
        const QString command = line.section(u' ', 0, 0);
        const QString rest = line.section(u' ', 1);
        const auto number = [&](int i) { return rest.section(u' ', i, i).toInt(); };
        if (line.isEmpty() || line.startsWith(u'#'))
            continue;
        if (command == QLatin1String("size")) {
            window->resize(number(0), number(1));
            QTest::qWait(150);
        } else if (command == QLatin1String("wait")) {
            QTest::qWait(number(0));
        } else if (command == QLatin1String("shot")) {
            QTest::qWait(250);
            window->grabWindow().save(out.filePath(rest + QStringLiteral(".png")));
        } else if (command == QLatin1String("zoom")) {
            const QImage part = window->grabWindow().copy(number(0), number(1), number(2), number(3));
            part.scaled(part.size() * 3).save(out.filePath(rest.section(u' ', 4) + QStringLiteral(".png")));
        } else if (command == QLatin1String("eval")) {
            evaluate(engine, rest);
        } else if (command == QLatin1String("until")) {
            if (!QTest::qWaitFor([&] { return evaluate(engine, rest).toBool(); }, 60000)) {
                qWarning().noquote() << "jamais vrai :" << rest;
                ++failures;
            }
        } else if (command == QLatin1String("click") || command == QLatin1String("hold")) {
            QQuickItem *item = nullptr;
            if (!QTest::qWaitFor([&] { return (item = find(window->contentItem(), rest)); }, 5000)) {
                qWarning().noquote() << "introuvable :" << rest;
                ++failures;
                continue;
            }
            reveal(item);
            held = item->mapToScene(QPointF(item->width() / 2, item->height() / 2)).toPoint();
            QTest::mousePress(window, Qt::LeftButton, {}, held);
            if (command == QLatin1String("click"))
                QTest::mouseRelease(window, Qt::LeftButton, {}, held);
            QTest::qWait(120);
        } else if (command == QLatin1String("release")) {
            QTest::mouseRelease(window, Qt::LeftButton, {}, held);
        } else if (command == QLatin1String("press")) {
            QTest::mouseClick(window, Qt::LeftButton, {}, { number(0), number(1) });
            QTest::qWait(120);
        } else if (command == QLatin1String("drag")) {
            const QPoint from(number(0), number(1)), to(number(2), number(3));
            QTest::mousePress(window, Qt::LeftButton, {}, from);
            qint64 longest = 0; // l'interface doit rester fluide pendant les calculs
            for (int i = 1; i <= 60; ++i) {
                QElapsedTimer clock;
                clock.start();
                QTest::mouseMove(window, from + (to - from) * i / 60);
                QTest::qWait(16);
                longest = qMax(longest, clock.elapsed() - 16);
            }
            qInfo("glissement : retard le plus long %lld ms", longest);
            QTest::mouseRelease(window, Qt::LeftButton, {}, to);
            QTest::qWait(120);
        } else if (command == QLatin1String("key")) {
            QTest::keySequence(window, QKeySequence(rest));
            QTest::qWait(80);
        } else {
            qWarning().noquote() << "commande inconnue :" << line;
            ++failures;
        }
    }
    qInfo("%d avertissement(s), %d échec(s)", warnings, failures);
    return warnings || failures ? 1 : 0;
}
