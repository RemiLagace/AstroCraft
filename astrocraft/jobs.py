"""Tâches longues (analyse, empilement, export) : une seule à la fois, annulable."""

import logging
import threading
import traceback
import uuid
from collections.abc import Callable

from .errors import UserError

log = logging.getLogger(__name__)


class Cancelled(Exception):
    pass


class Job:
    def __init__(self, kind: str, project_id: str):
        self.id = uuid.uuid4().hex[:12]
        self.kind = kind
        self.project_id = project_id
        self.state = "running"  # running | done | error | cancelled
        self.progress = 0.0
        self.step: dict = {"code": "starting", "params": {}}
        self.error: dict | None = None
        self.result = None
        self._cancel = threading.Event()

    def report(self, progress: float, code: str, **params) -> None:
        """Annonce l'avancement ; lève Cancelled si l'utilisateur a annulé."""
        self.check()
        self.progress = min(max(progress, 0.0), 1.0)
        self.step = {"code": code, "params": params}

    def check(self) -> None:
        if self._cancel.is_set():
            raise Cancelled

    @property
    def cancel_requested(self) -> bool:
        return self._cancel.is_set()

    def cancel(self) -> None:
        self._cancel.set()

    def as_dict(self) -> dict:
        return {
            "id": self.id,
            "kind": self.kind,
            "project": self.project_id,
            "state": self.state,
            "progress": round(self.progress, 4),
            "step": self.step,
            "error": self.error,
            "result": self.result,
        }


class JobRunner:
    def __init__(self):
        self._lock = threading.Lock()
        self.current: Job | None = None

    def start(self, kind: str, project_id: str, work: Callable[[Job], object]) -> Job:
        with self._lock:
            if self.current and self.current.state == "running":
                raise UserError("busy")
            job = self.current = Job(kind, project_id)
        threading.Thread(target=self._run, args=(job, work), daemon=True).start()
        return job

    @staticmethod
    def _run(job: Job, work: Callable[[Job], object]) -> None:
        try:
            job.result = work(job)
            job.progress = 1.0
            job.state = "done"
        except Cancelled:
            job.state = "cancelled"
        except UserError as e:
            job.error = e.as_dict()
            job.state = "error"
        except Exception as e:  # une tâche ne doit jamais rester « en cours » pour toujours
            log.error("tâche %s : %s", job.kind, traceback.format_exc())
            job.error = {"code": "unexpected", "params": {"detail": f"{type(e).__name__}: {e}"}}
            job.state = "error"
