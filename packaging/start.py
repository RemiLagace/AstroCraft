"""Point d'entrée de l'exécutable."""

import os
import sys

# L'exécutable apporte son propre OpenSSL, qui ne sait pas où ce système range ses certificats
if sys.platform == "linux" and "SSL_CERT_FILE" not in os.environ:
    for path in ("/etc/ssl/certs/ca-certificates.crt",  # Debian, Ubuntu, Arch
                 "/etc/pki/tls/certs/ca-bundle.crt",  # Fedora, Red Hat
                 "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem"):  # openSUSE, Alpine
        if os.path.isfile(path):
            os.environ["SSL_CERT_FILE"] = path
            break

from astrocraft.__main__ import main  # noqa: E402

main()
