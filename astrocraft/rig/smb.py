"""Lire un dossier partagé en réseau (SMB 2), sans mot de passe et sans jamais rien y écrire.

Un télescope intelligent partage ainsi ses photos. Le client du système ne suffit pas : Windows
refuse d'emblée un partage sans mot de passe, et Android n'en a pas. Seul le nécessaire est écrit
ici : ouvrir le partage, lister un dossier, lire un fichier. En Rust : `rust/rig/src/smb.rs`.
"""

import os
import socket
import struct
from collections.abc import Iterator
from dataclasses import dataclass

PORT = 445
CHUNK = 1 << 20  # lu d'un coup : en Wi-Fi, chaque aller-retour peut prendre 0,1 s
MAX_REPLY = CHUNK + 65536
MAX_ENTRIES = 50_000  # par dossier

NEGOTIATE, SESSION_SETUP, TREE_CONNECT, CREATE, CLOSE, READ, QUERY_DIRECTORY = 0, 1, 3, 5, 6, 8, 14
PENDING, MORE_PROCESSING, NO_MORE_FILES, END_OF_FILE = (
    0x103, 0xC0000016, 0x80000006, 0xC0000011)
LARGE_MTU = 4
EPOCH = 11_644_473_600  # secondes entre 1601 (Windows) et 1970
HEADER = "<4sHHIHHIIQIIQ16s"


class SmbError(OSError):
    """Refus du serveur ou réponse incompréhensible ; `status` = code NT, 0 si illisible."""

    def __init__(self, text: str, status: int = 0):
        super().__init__(f"{text} (0x{status:08x})" if status else text)
        self.status = status


@dataclass
class Entry:
    name: str
    folder: bool
    size: int
    modified: float  # secondes depuis 1970


def _utf16(text: str) -> bytes:
    return text.encode("utf-16-le", "surrogatepass")


def _hello() -> bytes:
    """Premier message NTLM : ce que l'on sait faire."""
    return b"NTLMSSP\0" + struct.pack("<II", 1, 0x00080205) + bytes(16)


def _nobody() -> bytes:
    """Dernier message NTLM : personne, sans nom ni mot de passe."""
    fields = struct.pack("<HHI", 1, 1, 64) + struct.pack("<HHI", 0, 0, 65) * 5
    return b"NTLMSSP\0" + struct.pack("<I", 3) + fields + struct.pack("<I", 0x00080A05) + b"\0"


class Share:
    """Un partage ouvert. Un seul fil à la fois ; se ferme avec `with`."""

    def __init__(self, host: str, name: str, port: int = PORT, timeout: float = 15):
        self._message = self._session = self._tree = 0
        self._credits, self._read = 1, 65536
        self._socket = socket.create_connection((host, port), timeout=timeout)
        try:
            self._open(host, name)
        except (struct.error, IndexError, UnicodeError) as e:
            self.close()
            raise SmbError("réponse illisible") from e
        except BaseException:
            self.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def close(self) -> None:
        self._socket.close()

    # --- messages

    def _receive(self, count: int) -> bytes:
        out = bytearray()
        while len(out) < count:
            piece = self._socket.recv(min(count - len(out), 1 << 18))
            if not piece:
                raise SmbError("connexion fermée")
            out += piece
        return bytes(out)

    def _ask(self, command: int, body: bytes, accept=(0,), size: int = 0) -> tuple[int, bytes]:
        """(statut, message entier avec son en-tête). `size` : octets attendus en réponse."""
        charge = max(1, (size + 65535) // 65536)
        number, self._message = self._message, self._message + charge
        head = struct.pack(HEADER, b"\xfeSMB", 64, charge, 0, command, 64, 0, 0, number, 0xFEFF,
                           self._tree, self._session, bytes(16))
        self._socket.sendall(struct.pack(">I", 64 + len(body)) + head + body)
        self._credits -= charge
        while True:
            length = struct.unpack(">I", self._receive(4))[0]
            if not 64 <= length <= MAX_REPLY:
                raise SmbError("réponse illisible")
            reply = self._receive(length)
            magic, _, _, status, kind, given, _, _, answered, _, tree, session, _ = struct.unpack(
                HEADER, reply[:64])
            if magic != b"\xfeSMB":
                raise SmbError("réponse illisible")
            self._credits += given
            if answered != number or status == PENDING:  # « j'y travaille » : la suite arrive
                continue
            if kind != command:
                raise SmbError("réponse illisible")
            if status not in accept:
                raise SmbError(f"refus de la commande {command}", status)
            if command == SESSION_SETUP:
                self._session = session
            elif command == TREE_CONNECT:
                self._tree = tree
            return status, reply

    def _open(self, host: str, name: str) -> None:
        dialects = struct.pack("<HH", 0x0202, 0x0210)
        _, r = self._ask(NEGOTIATE, struct.pack("<HHHHI16sQ", 36, 2, 1, 0, LARGE_MTU,
                                                os.urandom(16), 0) + dialects)
        if struct.unpack_from("<H", r, 68)[0] not in (0x0202, 0x0210):
            raise SmbError("version de SMB inconnue")
        abilities, _, most = struct.unpack_from("<III", r, 88)
        self._read = min(CHUNK if abilities & LARGE_MTU else 65536, max(most, 4096))
        for token, accept in ((_hello(), (MORE_PROCESSING,)), (_nobody(), (0,))):
            self._ask(SESSION_SETUP, struct.pack("<HBBIIHHQ", 25, 0, 1, 0, 0, 88, len(token), 0)
                      + token, accept)
        path = _utf16(f"\\\\{host}\\{name}")
        self._ask(TREE_CONNECT, struct.pack("<HHHH", 9, 0, 72, len(path)) + path)

    # --- fichiers

    def _create(self, path: str, folder: bool) -> tuple[bytes, int]:
        """Ouvre pour lire seulement : (poignée, taille)."""
        name = _utf16(path)
        body = struct.pack("<HBBIQQIIIIIHHII", 57, 0, 0, 2, 0, 0,
                           0x00100081, 0,  # lire le contenu et les attributs
                           7, 1,  # sans gêner le télescope ; seulement si le fichier existe
                           0x21 if folder else 0x40, 120, len(name), 0, 0)
        _, r = self._ask(CREATE, body + (name or b"\0"))
        return r[128:144], struct.unpack_from("<Q", r, 112)[0]

    def _release(self, handle: bytes) -> None:
        self._ask(CLOSE, struct.pack("<HHI", 24, 0, 0) + handle)

    def entries(self, path: str) -> list[Entry]:
        """Contenu d'un dossier (`MyWorks\\M 31`), dans l'ordre des noms."""
        try:
            return sorted(self._entries(path), key=lambda e: e.name)
        except (struct.error, UnicodeError) as e:
            raise SmbError("réponse illisible") from e

    def _entries(self, path: str) -> list[Entry]:
        handle, _ = self._create(path, True)
        out, star = [], _utf16("*")
        while True:
            status, r = self._ask(QUERY_DIRECTORY, struct.pack(
                "<HBBI16sHHI", 33, 1, 0, 0, handle, 96, len(star), 65536) + star,
                (0, NO_MORE_FILES))
            if status == NO_MORE_FILES:
                break
            start, length = struct.unpack_from("<HI", r, 66)
            data, at = r[start:start + length], 0
            while True:
                following, _, _, _, written, _, size, _, kind, count = struct.unpack_from(
                    "<IIQQQQQQII", data, at)
                name = data[at + 64:at + 64 + count].decode("utf-16-le", "replace")
                if name not in (".", ".."):
                    out.append(Entry(name, bool(kind & 0x10), size, written / 1e7 - EPOCH))
                if len(out) > MAX_ENTRIES:
                    raise SmbError("trop de fichiers")
                if not following:
                    break
                at += following
        self._release(handle)
        return out

    def read(self, path: str) -> Iterator[bytes]:
        """Le fichier, morceau par morceau. Coupé avant la fin annoncée, il lève une erreur."""
        handle, size = self._create(path, False)
        done = 0
        while done < size:
            # Le serveur n'accepte une grande lecture que s'il a donné assez de crédits
            count = min(self._read, size - done, max(self._credits, 1) * 65536)
            status, r = self._ask(READ, struct.pack("<HBBIQ16sIIIHH", 49, 80, 0, count, done,
                                                    handle, 1, 0, 0, 0, 0) + b"\0",
                                  (0, END_OF_FILE), count)
            piece = b""
            if status == 0:
                start, _, length = struct.unpack_from("<BBI", r, 66)
                piece = r[start:start + length]
            if not piece or len(piece) > count:
                raise SmbError("fichier coupé")
            done += len(piece)
            yield piece
        self._release(handle)
