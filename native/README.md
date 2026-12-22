# Moteur compilé (essai)

Alignement et rejet de l'empilement, retrait des étoiles, en Rust. Facultatif : sans ce module,
`stacking.py` et `stars.py` font le même calcul avec NumPy et OpenCV. Seul le tirage du grain ajouté
sous les étoiles change. `ASTROCRAFT_NATIVE=0` force le calcul en Python.

La détection des étoiles est celle de SEP, en C (dossier `sep/`) : il faut un compilateur C.

```
uvx maturin build --release -m native/Cargo.toml -i .venv/bin/python -o dist
uv pip install --force-reinstall --no-deps dist/astrocraft_native-*.whl
uv run pytest tests/test_native.py
```
