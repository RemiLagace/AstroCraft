# Ancienne version d'AstroCraft

Cette version, en Python, est remplacée par l'application native (`app/` et `rust/`). Son interface web ne reçoit plus de
nouveautés, et elle n'est plus proposée aux utilisateurs.

Ne pas effacer ce dossier pour autant :

- les tests comparent les calculs du moteur Rust aux siens : un calcul change des deux côtés ;
- l'application se sert de `web/locales/` (ses textes), de `web/icon.svg` et de `rig/targets.json`.

Ce qu'il faut faire avant de la supprimer : [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md).
