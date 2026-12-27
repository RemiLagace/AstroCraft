#include "backup.h"

#include <QDir>
#include <QJsonDocument>
#include <QJsonObject>

namespace {

bool photosWanted(const QString &home)
{
    QFile file(home + QStringLiteral("/settings.json"));
    return file.open(QIODevice::ReadOnly) && QJsonDocument::fromJson(file.readAll()).object().value(QLatin1String("backup_photos")).toBool();
}

QFileInfoList inside(const QString &folder)
{
    return QDir(folder).entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks);
}

} // namespace

QMap<QString, bool> backupMarks(const QString &home, const QString &documents)
{
    QMap<QString, bool> out;
    const auto add = [&out](const QString &folder, bool leave) {
        if (QFileInfo(folder).isDir())
            out.insert(folder, leave);
    };
    add(documents, !photosWanted(home));
    add(home + QStringLiteral("/catalogue"), true);
    const auto projects = inside(home + QStringLiteral("/projets"));
    for (const QFileInfo &project : projects) {
        add(project.filePath() + QStringLiteral("/cache"), true);
        const auto sets = inside(project.filePath() + QStringLiteral("/telechargements"));
        for (const QFileInfo &set : sets) {
            if (!set.fileName().startsWith(QLatin1String("telescope-"))) // nom donné par `gallery.rs`
                add(set.filePath(), true);
        }
    }
    return out;
}
