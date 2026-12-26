# SEP 1.4.1 (extract)

Source detection, taken from [SEP](https://github.com/sep-developers/sep), itself
taken from SExtractor (Emmanuel Bertin). LGPL 3 licence or later, see `LGPL_LICENSE.txt`, followed by the GPL 3 it builds on.

Four changes (December 2026). In `extract.c`, `clean` skips, group by group, the objects too far apart to affect each other: same
result, much faster in the Milky Way. Also there, `addobjroomy` grows the final list by doubling its room, instead of
one object at a time: on Android 12, each addition copied the whole list again. In `sepcore.h`, a single
`rand_r`, the one from Linux: each system has its own, and the same photo did not give the same stars everywhere.
For the same reason, `atan2`, `expf`, `log` and `pow` are replaced there by the ones in `src/math.rs`.

The Python package `sep` blocks Python during its calculations: the strips waited for one another. Called
from here, the same code works on several cores.
