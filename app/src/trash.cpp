#include "trash.h"

#include <QFile>
#include <QFileInfo>
#include <QUuid>

#include <filesystem>

namespace {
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
    const QString spare = info.absolutePath() + QStringLiteral("/.corbeille-") + QUuid::createUuid().toString(QUuid::WithoutBraces);
    if (!duplicate(path, spare))
        return false;
    const bool kept = move(path, &where) && !where.isEmpty();
    if (kept || QFileInfo::exists(path))
        QFile::remove(spare);
    else
        QFile::rename(spare, path);
    return kept;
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
