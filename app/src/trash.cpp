#include "trash.h"

#include <QDir>
#include <QFile>
#include <QFileInfo>

#include <filesystem>

namespace {
/// Suivi du nom du fichier. Jamais traduit : il faut le retrouver, même si la langue a changé.
const QString Prefix = QStringLiteral(".astrocraft-trash-");

/// Un double du fichier : un second nom si le disque sait le faire, une copie sinon (exFAT).
bool duplicate(const QString &path, const QString &spare)
{
    const std::filesystem::path from = QFileInfo(path).filesystemAbsoluteFilePath(), to = QFileInfo(spare).filesystemAbsoluteFilePath();
    std::error_code error;
    std::filesystem::create_hard_link(from, to, error);
    if (!error)
        return true;
    if (std::filesystem::copy_file(from, to, error) && !error)
        return true;
    std::filesystem::remove(to, error); // copie commencée : disque plein
    return false;
}
}

bool moveOrRestore(const QString &path, const Mover &move)
{
    QString where;
    const QFileInfo info(path);
    if (info.isDir()) // trop gros pour la corbeille, un dossier est refusé : essayé sous Windows
        return move(path, &where);
    restoreLeftovers(info.absolutePath()); // un ancien double prendrait la place du nouveau
    const QString spare = info.absoluteDir().filePath(Prefix + info.fileName());
    if (!duplicate(path, spare))
        return false;
    const bool kept = move(path, &where) && !where.isEmpty();
    if (kept || QFileInfo::exists(path))
        QFile::remove(spare);
    else
        QFile::rename(spare, path);
    return kept;
}

void restoreLeftovers(const QString &folder)
{
    const QDir dir(folder);
    for (const QString &spare : dir.entryList({ Prefix + QLatin1Char('*') }, QDir::Files | QDir::Hidden)) {
        const QString name = spare.sliced(Prefix.size());
        if (name.isEmpty())
            continue;
        if (dir.exists(name))
            QFile::remove(dir.filePath(spare));
        else
            QFile::rename(dir.filePath(spare), dir.filePath(name));
    }
}

bool moveToSystemTrash(const QString &path)
{
    const Mover system = [](const QString &p, QString *where) { return QFile::moveToTrash(p, where); };
#ifdef Q_OS_WIN
    // Windows efface pour de bon un fichier plus gros que la limite de sa corbeille, et Qt répond pourtant « vrai »
    return moveOrRestore(path, system);
#else
    return system(path, nullptr);
#endif
}
