# Ancienne version d'AstroCraft

Cette version, en Python, est remplacée par l'application native (`app/` et `rust/`). Son interface web ne reçoit plus de
nouveautés, et elle n'est plus proposée aux utilisateurs.

Ne pas effacer ce dossier pour autant : les tests comparent les calculs du moteur Rust aux siens. Un calcul change donc des
deux côtés.

L'application ne se sert de rien ici. C'est l'inverse : cette version lit les textes et l'icône dans `app/`, et la liste des
cibles dans `rust/rig/src/targets.json`. Elle ne marche donc que dans le dépôt : `uv run astrocraft`.

Ce qu'il faut faire avant de la supprimer : [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md).
