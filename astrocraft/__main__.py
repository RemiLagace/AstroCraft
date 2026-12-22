"""Lance AstroCraft et ouvre l'interface dans le navigateur."""

import argparse
import logging
import os
import socket
import threading
import time
import webbrowser

import uvicorn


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


def open_when_ready(host: str, port: int) -> None:
    for _ in range(100):
        try:
            socket.create_connection((host, port), 0.2).close()
            break
        except OSError:
            time.sleep(0.1)
    webbrowser.open(f"http://{host}:{port}/")


def main() -> None:
    parser = argparse.ArgumentParser(prog="astrocraft")
    parser.add_argument("--port", type=int, default=8642)
    parser.add_argument("--no-browser", action="store_true")
    args = parser.parse_args()
    logging.basicConfig(level=logging.WARNING)
    host = "127.0.0.1"
    port = free_port(host, args.port)
    print(f"AstroCraft : http://{host}:{port}/   (Ctrl+C pour quitter / to quit)")
    if not args.no_browser:
        threading.Thread(target=open_when_ready, args=(host, port), daemon=True).start()
    from .server import app

    uvicorn.run(app, host=host, port=port, log_level="warning")


if __name__ == "__main__":
    main()
