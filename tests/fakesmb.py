"""Petit partage SMB 2 pour les tests : juste ce que demande AstroCraft."""

import socket
import struct
import threading

HEADER = "<4sHHIHHIIQIIQ16s"
WHEN = 1_798_041_155  # 2026-12-23T15:52:35Z
MISSING, DENIED, NO_MORE, MORE = 0xC0000034, 0xC0000022, 0x80000006, 0xC0000016


class FakeShare:
    """`files` : {« MyWorks\\M 31\\a.fit »: contenu}. `denied` : fichiers refusés."""

    def __init__(self, files: dict[str, bytes], share: str = "EMMC Images"):
        self.files, self.share = files, share
        self.denied: set[str] = set()
        self.names: dict[str, str] = {}  # nom de fichier -> nom annoncé, pour un serveur hostile
        self.cut_after: int | None = None  # lectures avant de couper la connexion, une seule fois
        self.on_read = lambda path: None
        self.on_list = lambda path: None  # avant de donner le contenu d'un dossier
        self.reads: list[str] = []
        self.writes = 0  # demandes qui pourraient changer quelque chose dans le télescope
        self.links: list[socket.socket] = []
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        self.host = f"127.0.0.1:{self.port}"
        threading.Thread(target=self._accept, daemon=True).start()

    def close(self) -> None:
        try:
            self.listener.shutdown(socket.SHUT_RDWR)  # réveille `accept`
        except OSError:
            pass  # déjà fermé, ou système qui s'en passe
        self.listener.close()
        for link in self.links:
            link.close()

    def _accept(self) -> None:
        while True:
            try:
                link, _ = self.listener.accept()
            except OSError:
                return
            self.links.append(link)
            threading.Thread(target=self._serve, args=(link,), daemon=True).start()

    def _serve(self, link) -> None:
        opened: dict[int, list] = {}
        file = link.makefile("rb")
        try:
            while size := file.read(4):
                m = file.read(struct.unpack(">I", size)[0])
                command, credits = struct.unpack_from("<HH", m, 12)
                number = struct.unpack_from("<Q", m, 24)[0]
                answer = self._answer(command, m, opened)
                if answer is None:
                    link.shutdown(socket.SHUT_RDWR)
                    return
                status, body = answer
                if command == 8:  # comme un disque lent : « j'y travaille », puis la réponse
                    self._send(link, command, number, 0x103, bytes(9), 0)
                self._send(link, command, number, status, body, credits)
        except (OSError, struct.error):
            pass
        finally:
            link.close()

    @staticmethod
    def _send(link, command, number, status, body, credits) -> None:
        head = struct.pack(HEADER, b"\xfeSMB", 64, 1, status, command, credits, 1, 0, number, 0, 7,
                           9, bytes(16))
        link.sendall(struct.pack(">I", 64 + len(body)) + head + body)

    def _answer(self, command, m, opened):
        if command == 0:
            return 0, struct.pack("<HHHH16sIIIIQQHHI", 65, 1, 0x0210, 0, bytes(16), 4, 1 << 23,
                                  1 << 23, 1 << 23, 0, 0, 128, 0, 0)
        if command == 1:
            start, size = struct.unpack_from("<HH", m, 76)
            kind = struct.unpack_from("<I", m[start:start + size], 8)[0]
            return MORE if kind == 1 else 0, struct.pack("<HHHH", 9, 0, 72, 0)
        if command == 3:
            start, size = struct.unpack_from("<HH", m, 68)
            path = m[start:start + size].decode("utf-16-le")
            known = path.rpartition("\\")[2] == self.share
            return 0 if known else 0xC00000CC, struct.pack("<HBBIII", 16, 1, 0, 0, 0, 0)
        if command == 5:
            return self._open(m, opened)
        if command == 6:
            opened.pop(struct.unpack_from("<Q", m, 72)[0], None)
            return 0, bytes(60)
        if command == 8:
            count, offset, handle = struct.unpack_from("<IQQ", m, 68)
            path = opened[handle][0]
            self.reads.append(path)
            self.on_read(path)
            if self.cut_after is not None:
                self.cut_after -= 1
                if self.cut_after < 0:
                    self.cut_after = None
                    return None
            data = self.files[path][offset:offset + count]
            return 0, struct.pack("<HBBIII", 17, 80, 0, len(data), 0, 0) + data
        if command == 14:
            handle = struct.unpack_from("<Q", m, 72)[0]
            path, told = opened[handle]
            if told:
                return NO_MORE, bytes(9)
            opened[handle][1] = True
            self.on_list(path)
            data = self._listing(path)
            return 0, struct.pack("<HHI", 9, 72, len(data)) + data
        self.writes += command in (9, 17)  # écrire, renommer ou effacer
        return 0xC00000BB, bytes(9)

    def _open(self, m, opened):
        access, _, _, how, options = struct.unpack_from("<5I", m, 88)
        # Lire seulement ; ouvrir ce qui existe, sans le créer ni l'écraser ; ne pas effacer
        self.writes += bool(access & ~0x00120089) or how != 1 or bool(options & 0x1000)
        start, size = struct.unpack_from("<HH", m, 108)
        path = m[start:start + size].decode("utf-16-le")
        if path in self.denied:
            return DENIED, bytes(9)
        if path not in self.files and not any(f.startswith(f"{path}\\") for f in self.files):
            return MISSING, bytes(9)
        handle = max(opened, default=0) + 1
        opened[handle] = [path, False]
        length = len(self.files.get(path, b""))
        return 0, struct.pack("<HBBIQQQQQQIIQQII", 89, 0, 0, 1, 0, 0, 0, 0, length, length, 0, 0,
                              handle, 0, 0, 0)

    def _listing(self, folder: str) -> bytes:
        inside = {".": None, "..": None}
        for path, data in self.files.items():
            if path.startswith(f"{folder}\\"):
                name, _, rest = path[len(folder) + 1:].partition("\\")
                inside[name] = None if rest else len(data)
        out, last = bytearray(), 0
        for i, (name, size) in enumerate(inside.items()):
            text = self.names.get(name, name).encode("utf-16-le")
            when = (WHEN + 11_644_473_600) * 10_000_000
            last = len(out)
            out += struct.pack("<IIQQQQQQII", 0, i, when, when, when, when, size or 0, size or 0,
                               0x10 if size is None else 0x80, len(text)) + text
            out += bytes(-len(out) % 8)
            struct.pack_into("<I", out, last, len(out) - last)
        struct.pack_into("<I", out, last, 0)
        return bytes(out)


def telescope(folder) -> dict[str, bytes]:
    """Mémoire d'un Seestar : un objet avec ses photos brutes, et une vidéo du Soleil."""
    import synth  # ici seulement : le reste de ce module ne demande rien d'autre que Python

    sky = synth.field(count=120)
    files = {}
    for i in range(3):
        path = folder / f"Light_M 31_10.0s_IRCUT_2026122{i}.fit"
        synth.write(path, synth.frame(sky, synth.transform(dx=2.0 * i), seed=i), EXPTIME=10.0,
                    IMAGETYP="Light", OBJECT="M 31", FILTER="IRCUT")
        files[f"MyWorks\\M 31_sub\\{path.name}"] = path.read_bytes()
        files[f"MyWorks\\M 31_sub\\{path.stem}.jpg"] = b"\xff\xd8\xff brute"
        files[f"MyWorks\\M 31_sub\\{path.stem}_thn.jpg"] = b"\xff\xd8\xff petite brute"
    path = folder / "Stacked_3_M 31_10.0s.fit"
    synth.write(path, synth.frame(sky, synth.transform(), seed=9), EXPTIME=10.0, STACKCNT=3)
    files[f"MyWorks\\M 31\\{path.name}"] = path.read_bytes()
    files["MyWorks\\M 31\\Stacked_3_M 31_10.0s.jpg"] = b"\xff\xd8\xff pile"
    files["MyWorks\\M 31\\Stacked_3_M 31_10.0s_thn.jpg"] = b"\xff\xd8\xff petite pile"
    files["MyWorks\\Solar_video\\2026-12-23-Solar.mp4"] = b"video" * 1000
    files["MyWorks\\Solar_video\\2026-12-23-Solar.avi.txt"] = b"notes"
    return files
