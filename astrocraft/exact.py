"""Fonctions pareilles sur tous les systèmes, comme `native/src/math.rs`."""

import numpy as np


def hypot(x, y):
    """Celle du système arrondit parfois autrement : de quoi écarter d'autres pixels."""
    return np.sqrt(x * x + y * y)
