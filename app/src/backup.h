// Ce que la sauvegarde de l'appareil (iCloud ou ordinateur) peut laisser de côté : des gigaoctets qui se refont ou se retrouvent.
#pragma once

#include <QMap>
#include <QString>

/// Dossiers à marquer, parmi ceux qui existent : vrai s'il faut les laisser de côté. Ce sont les calculs, le catalogue
/// d'étoiles, les photos des archives publiques et, sauf si le réglage `backup_photos` les demande, celles que l'utilisateur
/// dépose dans `documents`. Le reste est toujours sauvegardé : projets, réglages, images exportées, et photos prises ou
/// copiées d'un télescope, dont l'appareil a peut-être le seul exemplaire.
QMap<QString, bool> backupMarks(const QString &home, const QString &documents);
