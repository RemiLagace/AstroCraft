"""Interface commune aux pilotes de matériel.

Les opérations longues bloquent jusqu'à la fin et reçoivent un événement `cancel` : le
gestionnaire les lance dans un fil à part. `status` et `abort` restent rapides et peuvent être
appelés pendant qu'une autre opération est en cours.
"""

import threading
from dataclasses import dataclass, field

import numpy as np


class Stopped(Exception):
    """L'opération a été interrompue par l'utilisateur."""


@dataclass
class Frame:
    data: np.ndarray  # telle que donnée par la caméra
    header: dict = field(default_factory=dict)  # mots-clés FITS utiles venant du matériel


class Driver:
    name = ""
    real = True  # du vrai matériel peut heurter son trépied : protections supplémentaires
    meridian = True  # peut heurter son pied au-delà du méridien (faux pour une altazimutale)
    speed = 1.0  # secondes de pose simulées par seconde réelle

    @property
    def alive(self) -> bool:
        return True

    def names(self) -> dict:
        """{mount, camera, wheel, focuser} : nom de chaque appareil, ou None."""
        raise NotImplementedError

    def filters(self) -> list[str]:
        """Noms bruts des filtres, dans l'ordre de la roue."""
        return []

    def status(self) -> dict:
        """{mount: {ra, dec, tracking, slewing, parked}, camera: {width, height, temperature},
        filter: indice ou None, focuser: {position, max, moving}} ; None si absent."""
        raise NotImplementedError

    def exposure_limits(self) -> tuple[float, float]:
        return 0.001, 3600.0

    def abort(self) -> None:
        """Arrête tout tout de suite, suivi compris."""
        raise NotImplementedError

    def stop_tracking(self) -> None:
        raise NotImplementedError

    def stop_mount(self) -> None:
        """Répète l'arrêt, pour la monture seulement : la caméra peut déjà servir à autre chose."""
        self.abort()

    def still(self) -> bool | None:
        """La monture dit-elle, maintenant, qu'elle ne bouge plus et ne suit plus ? None : pas de
        réponse. Jamais d'après un état supposé ou gardé en mémoire."""
        mount = self.status()["mount"]
        return not mount or not (mount["slewing"] or mount["tracking"])

    def slew(self, ra: float, dec: float, cancel: threading.Event) -> None:
        raise NotImplementedError

    def park(self, cancel: threading.Event) -> None:
        raise NotImplementedError

    def unpark(self, cancel: threading.Event) -> None:
        raise NotImplementedError

    def move_focus(self, position: int, cancel: threading.Event) -> None:
        raise NotImplementedError

    def select_filter(self, index: int, cancel: threading.Event) -> None:
        raise NotImplementedError

    def expose(self, seconds: float, cancel: threading.Event) -> Frame:
        raise NotImplementedError

    def close(self) -> None:
        pass
