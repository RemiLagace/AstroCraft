# SEP 1.4.1 (extrait)

Détection des sources, tirée de [SEP](https://github.com/sep-developers/sep), lui-même
tiré de SExtractor (Emmanuel Bertin). Licence LGPL 3 ou ultérieure, voir `LGPL_LICENSE.txt`, suivi de la GPL 3 sur laquelle elle s'appuie.

Quatre modifications (décembre 2026). Dans `extract.c`, `clean` saute par groupes les objets trop éloignés pour se gêner : même
résultat, bien plus vite dans la Voie lactée. Toujours là, `addobjroomy` agrandit la liste finale en doublant sa place, et non
d'un objet à la fois : sous Android 12, chaque ajout recopiait toute la liste. Dans `sepcore.h`, un seul
`rand_r`, celui de Linux : chaque système a le sien, et la même photo ne donnait pas les mêmes étoiles partout.
Pour la même raison, `atan2`, `expf`, `log` et `pow` y sont remplacées par celles de `src/math.rs`.

Le paquet Python `sep` bloque Python pendant ses calculs : les bandes s'attendaient l'une l'autre. Appelé
d'ici, le même code travaille sur plusieurs cœurs.
