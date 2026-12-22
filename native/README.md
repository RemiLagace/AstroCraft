# Moteur compilé (essai)

Alignement et rejet de l'empilement, en Rust. Facultatif : sans ce module, `astrocraft/stacking.py`
fait le même calcul avec NumPy et OpenCV. `ASTROCRAFT_NATIVE=0` force le calcul en Python.

```
uvx maturin build --release -m native/Cargo.toml -i .venv/bin/python -o dist
uv pip install --force-reinstall --no-deps dist/astrocraft_native-*.whl
uv run pytest tests/test_native.py
```
