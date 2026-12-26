// Corbeille : un fichier que le système efface au lieu de le garder revient à sa place. Rien ne va dans la vraie corbeille.
#include "trash.h"

#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QTest>

using namespace Qt::StringLiterals;

class Trash : public QObject {
    Q_OBJECT

private slots:
    void init()
    {
        m_folder = std::make_unique<QTemporaryDir>();
        QVERIFY(QDir(m_folder->path()).mkdir(u"exports"_s));
        QFile file(image());
        QVERIFY(file.open(QIODevice::WriteOnly));
        file.write("une image");
    }

    /// Windows, quand le fichier dépasse la limite de la corbeille : il répond « vrai », sans dire où est le fichier.
    void un_fichier_efface_revient()
    {
        QVERIFY(!moveOrRestore(image(), [](const QString &path, QString *) { return QFile::remove(path); }));
        QCOMPARE(exports(), QStringList { u"été.tif"_s });
        QCOMPARE(content(image()), "une image");
    }

    void un_fichier_garde_part_sans_laisser_de_double()
    {
        const QString bin = m_folder->filePath(u"corbeille.tif"_s);
        QVERIFY(moveOrRestore(image(), [&](const QString &path, QString *where) { return QFile::rename(path, *where = bin); }));
        QCOMPARE(exports(), QStringList());
        QCOMPARE(content(bin), "une image");
    }

    void un_refus_ne_change_rien()
    {
        QVERIFY(!moveOrRestore(image(), [](const QString &, QString *) { return false; }));
        QCOMPARE(exports(), QStringList { u"été.tif"_s });
        QCOMPARE(content(image()), "une image");
    }

    void un_fichier_absent_est_refuse()
    {
        bool asked = false;
        QVERIFY(!moveOrRestore(image() + u"f"_s, [&](const QString &, QString *) { return asked = true; }));
        QVERIFY(!asked);
        QCOMPARE(exports(), QStringList { u"été.tif"_s });
    }

    /// AstroCraft fermé de force : le double est encore là, et le fichier aussi, ou non.
    void un_double_oublie_est_remis_ou_efface()
    {
        const QString folder = m_folder->filePath(u"exports"_s), spare = folder + u"/.astrocraft-trash-été.tif"_s;
        QVERIFY(QFile::copy(image(), spare));
        restoreLeftovers(folder); // rien n'était encore parti
        QCOMPARE(exports(), QStringList { u"été.tif"_s });

        QVERIFY(QFile::rename(image(), spare));
        restoreLeftovers(folder); // c'est peut-être le seul exemplaire
        QCOMPARE(exports(), QStringList { u"été.tif"_s });
        QCOMPARE(content(image()), "une image");
    }

    void un_ancien_double_ne_gene_pas()
    {
        QFile old(m_folder->filePath(u"exports/.astrocraft-trash-été.tif"_s));
        QVERIFY(old.open(QIODevice::WriteOnly) && old.write("coupé") > 0);
        old.close();
        QVERIFY(!moveOrRestore(image(), [](const QString &path, QString *) { return QFile::remove(path); }));
        QCOMPARE(exports(), QStringList { u"été.tif"_s });
        QCOMPARE(content(image()), "une image");
    }

    /// Le nom du double, tant que le système travaille : c'est lui qu'une prochaine ouverture cherchera.
    void le_double_porte_le_nom_du_fichier()
    {
        QStringList during;
        QVERIFY(!moveOrRestore(image(), [&](const QString &, QString *) { during = exports(); return false; }));
        during.sort();
        QCOMPARE(during, (QStringList { u".astrocraft-trash-été.tif"_s, u"été.tif"_s }));
    }

    void un_dossier_suit_la_reponse_du_systeme()
    {
        const QString folder = m_folder->filePath(u"exports"_s);
        QVERIFY(!moveOrRestore(folder, [](const QString &, QString *) { return false; }));
        const auto rename = [&](const QString &path, QString *where) { return QDir().rename(path, *where = m_folder->filePath(u"parti"_s)); };
        QVERIFY(moveOrRestore(folder, rename));
        QCOMPARE(QDir(m_folder->path()).entryList(QDir::AllEntries | QDir::Hidden | QDir::NoDotAndDotDot), QStringList { u"parti"_s });
    }

private:
    QString image() const { return m_folder->filePath(u"exports/été.tif"_s); }
    QStringList exports() const
    {
        return QDir(m_folder->filePath(u"exports"_s)).entryList(QDir::AllEntries | QDir::Hidden | QDir::NoDotAndDotDot);
    }
    static QByteArray content(const QString &path)
    {
        QFile file(path);
        return file.open(QIODevice::ReadOnly) ? file.readAll() : QByteArray();
    }
    std::unique_ptr<QTemporaryDir> m_folder;
};

QTEST_GUILESS_MAIN(Trash)
#include "tst_trash.moc"
