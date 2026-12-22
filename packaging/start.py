"""Point d'entrée de l'exécutable."""

import os
import subprocess
import sys

# macOS ne lance pas deux fois une app déjà ouverte : sans fenêtre à montrer, un deuxième
# double-clic donnerait une erreur. Le programme continue donc à part, et l'app elle-même se
# termine aussitôt ; le double-clic suivant la relance, et elle remontre la page.
if (sys.platform == "darwin" and os.getppid() == 1 and len(sys.argv) == 1
        and "ASTROCRAFT_DETACHED" not in os.environ):
    subprocess.Popen([sys.executable], start_new_session=True, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     env={**os.environ, "ASTROCRAFT_DETACHED": "1",
                          "PYINSTALLER_RESET_ENVIRONMENT": "1"})
    sys.exit()

# L'exécutable apporte son propre OpenSSL, qui ne sait pas où ce système range ses certificats
if sys.platform == "linux" and "SSL_CERT_FILE" not in os.environ:
    for path in ("/etc/ssl/certs/ca-certificates.crt",  # Debian, Ubuntu, Arch
                 "/etc/pki/tls/certs/ca-bundle.crt",  # Fedora, Red Hat
                 "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem"):  # openSUSE, Alpine
        if os.path.isfile(path):
            os.environ["SSL_CERT_FILE"] = path
            break

# Sous Windows, le programme n'a pas de console : ce qu'il écrirait ferait une erreur
if sys.stdout is None:
    sys.stdout = open(os.devnull, "w", encoding="utf-8")
if sys.stderr is None:
    sys.stderr = open(os.devnull, "w", encoding="utf-8")

from astrocraft.__main__ import main  # noqa: E402

main()
