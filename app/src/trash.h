// Mettre à la corbeille sans jamais effacer pour de bon.
#pragma once

#include <QString>

#include <functional>

/// Met un fichier ou un dossier à la corbeille, et écrit dans `where` où il s'y trouve. Faux si le système refuse.
using Mover = std::function<bool(const QString &path, QString *where)>;

/// Appelle `move`. S'il efface un fichier au lieu de le garder, le remet en place et rend faux.
bool moveOrRestore(const QString &path, const Mover &move);

/// La corbeille du système. Faux si elle refuse : rien n'est alors supprimé.
bool moveToSystemTrash(const QString &path);
