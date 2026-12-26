# Boucles de calcul

Lecture et analyse des photos, alignement et rejet, netteté, retrait des étoiles, en Rust. Le moteur (`rust/`) s'en sert.

La détection des étoiles est celle de SEP, en C (dossier `sep/`) : il faut un compilateur C.

```
cd native && cargo test --release     # empreintes des images : les mêmes sur chaque système
```
