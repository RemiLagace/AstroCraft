"""Lance AstroCraft et ouvre l'interface dans le navigateur."""

import argparse
import json
import logging
import os
import socket
import sys
import threading
import time
import urllib.request
import webbrowser

import uvicorn

from . import COMMIT, __version__
from .engine import native

PORT = 8642


def free_port(host: str, wanted: int) -> int:
    for port in range(wanted, wanted + 20):
        with socket.socket() as s:
            if os.name != "nt":  # sinon le port paraît occupé juste après une fermeture
                s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            try:
                s.bind((host, port))
                return port
            except OSError:
                continue
    raise SystemExit(f"Aucun port libre / no free port: {wanted}-{wanted + 19}")


def already_open(host: str, port: int) -> bool:
    """Un AstroCraft tourne-t-il déjà ici ? Un deuxième double-clic doit seulement le remontrer."""
    direct = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with direct.open(f"http://{host}:{port}/api/info", timeout=2) as r:
            return {"version", "locales", "home"} <= json.load(r).keys()
    except (OSError, ValueError, AttributeError):
        return False


def system_libraries() -> str | None:
    """Dossiers de bibliothèques voulus par le système, sans ceux de l'exécutable."""
    if getattr(sys, "frozen", False):
        return os.environ.get("LD_LIBRARY_PATH_ORIG")
    return os.environ.get("LD_LIBRARY_PATH")


LIBRARIES = system_libraries()  # lu avant l'import d'OpenCV, qui ajoute les siennes


def show(url: str) -> None:
    """Ouvre le navigateur avec les bibliothèques du système : avec les nôtres, il peut planter."""
    if LIBRARIES is None:
        os.environ.pop("LD_LIBRARY_PATH", None)
    else:
        os.environ["LD_LIBRARY_PATH"] = LIBRARIES
    webbrowser.open(url)


def open_when_ready(host: str, port: int) -> None:
    for _ in range(100):
        try:
            socket.create_connection((host, port), 0.2).close()
            break
        except OSError:
            time.sleep(0.1)
    show(f"http://{host}:{port}/")


def main() -> None:
    parser = argparse.ArgumentParser(prog="astrocraft")
    parser.add_argument("--port", type=int)
    parser.add_argument("--no-browser", action="store_true")
    engine = "Rust" if native else "Python"
    parser.add_argument("--version", action="version",
                        version=" ".join(filter(None, (
                            "AstroCraft", __version__, COMMIT, f"({engine})"))))
    args = parser.parse_args()
    logging.basicConfig(level=logging.WARNING)
    host = "127.0.0.1"
    if args.port is None and not args.no_browser and already_open(host, PORT):
        show(f"http://{host}:{PORT}/")
        return
    port = free_port(host, args.port or PORT)
    print(f"AstroCraft : http://{host}:{port}/   (Ctrl+C pour quitter / to quit)", flush=True)
    if not args.no_browser:
        threading.Thread(target=open_when_ready, args=(host, port), daemon=True).start()
    from .server import app, presence, stays_open

    # Une page restée ouverte ne doit pas empêcher de quitter
    server = uvicorn.Server(uvicorn.Config(app, host=host, port=port, log_level="warning",
                                           timeout_graceful_shutdown=3))

    def leave():
        app.state.closing = server.should_exit = True

    app.state.quit = leave
    if not args.no_browser:  # lancé à la main ou par un script : c'est à lui de décider
        app.state.auto_quit = True
        presence.watch(stays_open, leave)
    server.run()


if __name__ == "__main__":
    main()
