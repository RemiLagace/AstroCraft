# Moteur compilé

Lecture et analyse des photos, alignement et rejet, netteté, retrait des étoiles, en Rust. Facultatif : sans
ce module, le même calcul se fait avec NumPy et OpenCV. Seul le tirage du grain ajouté
sous les étoiles change. `ASTROCRAFT_NATIVE=0` force le calcul en Python.

Les liaisons avec Python sont dans `src/python.rs`, derrière l'option `python` (activée d'origine). L'application
native (`rust/`) se sert des mêmes calculs sans elle : `cargo test --no-default-features`.

La détection des étoiles est celle de SEP, en C (dossier `sep/`) : il faut un compilateur C.

```
uvx maturin build --release -m native/Cargo.toml -i .venv/bin/python -o dist
uv pip install --force-reinstall --no-deps dist/astrocraft_native-*.whl
uv run pytest tests/test_native.py
```
