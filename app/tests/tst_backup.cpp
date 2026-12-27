// Sauvegarde de l'appareil : seuls les dossiers qui se refont ou se retrouvent sont laissés de côté.
#include "backup.h"

#include <QDir>
#include <QTemporaryDir>
#include <QTest>

using Marks = QMap<QString, bool>;

class TestBackup : public QObject {
    Q_OBJECT
private slots:
    void laisseCeQuiSeRefait();
    void gardeCeQuiEstUnique();
    void photosAuChoix();
    void ignoreCeQuiManque();

private:
    static Marks found(const QTemporaryDir &at, const QStringList &folders, const QByteArray &settings = {})
    {
        for (const QString &folder : folders)
            QDir().mkpath(at.filePath(folder));
        if (!settings.isEmpty()) {
            QDir().mkpath(at.filePath(QStringLiteral("maison")));
            QFile file(at.filePath(QStringLiteral("maison/settings.json")));
            if (!file.open(QIODevice::WriteOnly) || file.write(settings) != settings.size())
                qFatal("réglages non écrits");
        }
        Marks out;
        const Marks all = backupMarks(at.filePath(QStringLiteral("maison")), at.filePath(QStringLiteral("Documents")));
        for (auto it = all.cbegin(); it != all.cend(); ++it)
            out.insert(QDir(at.path()).relativeFilePath(it.key()), it.value());
        return out;
    }
};

void TestBackup::laisseCeQuiSeRefait()
{
    const QTemporaryDir at;
    const QStringList folders{ QStringLiteral("Documents"), QStringLiteral("maison/catalogue"), QStringLiteral("maison/projets/M 31/cache"),
                               QStringLiteral("maison/projets/M 31/telechargements/m31-lco-a1b2c3"), QStringLiteral("maison/projets/Été/cache") };
    Marks wanted;
    for (const QString &folder : folders)
        wanted.insert(folder, true);
    QCOMPARE(found(at, folders), wanted);
}

void TestBackup::gardeCeQuiEstUnique()
{
    const QTemporaryDir at;
    QCOMPARE(found(at, { QStringLiteral("maison/projets/M31/captures"), QStringLiteral("maison/projets/M31/exports"),
                         QStringLiteral("maison/projets/M31/telechargements/telescope-seestar") }), Marks());
}

void TestBackup::photosAuChoix()
{
    const QTemporaryDir at;
    const QString photos = QStringLiteral("Documents"), cache = QStringLiteral("maison/projets/M31/cache");
    // Demandées, la marque déjà posée doit être retirée ; les calculs, eux, ne sont jamais sauvegardés
    QCOMPARE(found(at, { photos, cache }, R"({"backup_photos": true})"), (Marks{ { photos, false }, { cache, true } }));
    QCOMPARE(found(at, {}, R"({"backup_photos": false})"), (Marks{ { photos, true }, { cache, true } }));
    QCOMPARE(found(at, {}, "{abîmé"), (Marks{ { photos, true }, { cache, true } }));
}

void TestBackup::ignoreCeQuiManque()
{
    const QTemporaryDir at;
    QCOMPARE(found(at, {}), Marks());
}

QTEST_GUILESS_MAIN(TestBackup)
#include "tst_backup.moc"
