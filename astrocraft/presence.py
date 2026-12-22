"""Ferme AstroCraft quand plus personne ne le regarde.

Lancé d'un double-clic, AstroCraft n'a pas de fenêtre : fermer l'onglet le laisserait tourner pour
toujours. Chaque page garde donc une connexion ouverte ; elle tombe avec l'onglet. Un simple signal
régulier ne conviendrait pas : les navigateurs ralentissent les onglets en arrière-plan.
"""

import threading
import time
from collections.abc import Callable

DELAY = 180.0  # secondes sans page : le temps de rouvrir un onglet fermé par erreur
TICK = 5.0


class Presence:
    def __init__(self, clock: Callable[[], float] = time.monotonic):
        self._clock = clock
        self._lock = threading.Lock()
        self._pages = 0
        self._seen = False  # tant qu'aucune page n'est venue, le navigateur tarde peut-être
        self._last = clock()

    def touch(self) -> None:
        self._last = self._clock()

    def enter(self) -> None:
        with self._lock:
            self._pages += 1
            self._seen = True

    def leave(self) -> None:
        with self._lock:
            self._pages -= 1
        self.touch()

    def gone(self, busy: bool) -> bool:
        """Vrai s'il est temps de fermer. Le délai repart à zéro à la fin d'un travail."""
        if busy or self._pages or not self._seen:
            self.touch()
            return False
        return self._clock() - self._last >= DELAY

    def watch(self, busy: Callable[[], bool], close: Callable[[], None]) -> None:
        def run():
            while not self.gone(busy()):
                time.sleep(TICK)
            close()

        threading.Thread(target=run, daemon=True).start()
