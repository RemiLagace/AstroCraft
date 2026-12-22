"""Erreurs destinées à l'utilisateur.

Le serveur n'envoie jamais de phrase : seulement un code et des paramètres.
L'interface les traduit en langage clair (astrocraft/web/i18n.js, clés « err.* »).
"""


class UserError(Exception):
    def __init__(self, code: str, **params):
        super().__init__(f"{code} {params}" if params else code)
        self.code = code
        self.params = params

    def as_dict(self) -> dict:
        return {"code": self.code, "params": self.params}
