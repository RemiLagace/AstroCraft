# Calculation loops

Reading and analysing photos, alignment and rejection, sharpening, star removal, in Rust. The engine (`rust/`) uses them.

Star detection is the one from SEP, in C (`sep/` folder): a C compiler is needed.

```
cd native && cargo test --release     # image fingerprints: the same on every system
```
