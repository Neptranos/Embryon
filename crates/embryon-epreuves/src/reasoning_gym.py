"""Pont entre Embryon et reasoning-gym (Open-Thought, Apache-2.0), exécuté dans le bac à sable.

Lit demande.json et écrit une ligne JSON sur la sortie :
- {"action": "fabriquer", "graine": 1, "par_genre": 2, "niveau": 2} -> des questions neuves
  (toujours les mêmes pour une même graine) ;
- {"action": "noter", "reponses": [{"id": "genre/0", "jeton": "…", "reponse": "…"}]} -> notes
  du correcteur officiel de chaque genre (le jeton contient la question complète, telle que
  fabriquée : refabriquer à partir de la graine ne donne pas toujours la même).
"""
import base64
import contextlib
import glob
import importlib.abc
import importlib.machinery
import json
import os
import pickle
import sys
import types
import zipfile

ICI = os.path.dirname(os.path.abspath(__file__))
for roue in sorted(glob.glob(os.path.join(ICI, "*.whl"))):
    if os.path.basename(roue).startswith("reasoning_gym"):
        # Certains de ses dossiers n'ont pas de __init__.py : illisibles depuis l'archive.
        dossier = os.path.join(ICI, "rg")
        with zipfile.ZipFile(roue) as z:
            z.extractall(dossier)
        sys.path.insert(0, dossier)
    else:
        sys.path.insert(0, roue)

# Dépendances facultatives absentes du bac à sable (certaines sont en C) : remplacées par un
# module vide (gzip compris : pas de zlib). Seuls les genres qui s'en servent vraiment échouent, et ils sont écartés.
FACULTATIVES = {
    "arckit", "bfi", "cellpylib", "magiccube", "numpy", "pycosat", "pyfiglet",
    "dateutil", "gzip", "pytz", "tabulate", "yaml", "zss",
}


class Rien:
    """Accepte tout à l'import, ne fait rien ensuite."""

    def __getattr__(self, nom):
        if nom.startswith("__"):
            raise AttributeError(nom)
        return Rien()

    def __call__(self, *_a, **_k):
        return Rien()

    def __iter__(self):
        return iter(())


class Vide(types.ModuleType):
    __path__ = []

    def __getattr__(self, nom):
        if nom.startswith("__"):
            raise AttributeError(nom)
        return Rien()


class Absentes(importlib.abc.MetaPathFinder, importlib.abc.Loader):
    def find_spec(self, nom, chemin, cible=None):
        if nom.split(".")[0] in FACULTATIVES:
            return importlib.machinery.ModuleSpec(nom, self, is_package=True)

    def create_module(self, spec):
        return Vide(spec.name)

    def exec_module(self, module):
        pass


sys.meta_path.insert(0, Absentes())

# sympy demande seulement la taille d'un entier C, et le bac à sable n'a pas ctypes.
ctypes = types.ModuleType("ctypes")
ctypes.c_long = "long"
ctypes.sizeof = lambda _type: 4
sys.modules["ctypes"] = ctypes

ECARTES = {
    # Longues recopies ou dessins, pas du raisonnement.
    "arc_1d", "arc_agi", "composite", "figlet_font", "game_of_life", "game_of_life_halting",
    "rearc", "rubiks_cube", "string_synthesis",
    # Trop lent à fabriquer, ou correcteur qui refuse sa propre réponse.
    "advanced_geometry", "bf", "boxnet", "graph_color", "jugs", "propositional_logic", "rush_hour",
    # Énoncés tirés de GSM-Symbolic (Apple), dont la licence interdit l'usage commercial.
    "gsm_symbolic",
}
LONGUEUR_MAX = 5000


def questions(d):
    from reasoning_gym.factory import DATASETS, create_curriculum, create_dataset

    voulus = d.get("genres") or sorted(DATASETS)
    sortie, echecs = {}, {}
    for nom in voulus:
        if nom in ECARTES:
            continue
        try:
            jeu = None
            # Le plus difficile qui reste d'une longueur raisonnable.
            for niveau in range(d["niveau"], -1, -1):
                try:
                    c = create_curriculum(nom)
                    for a in c.attributes:
                        c.set_attr_level(a, min(niveau, len(c.attributes[a].levels) - 1))
                    essai = create_dataset(
                        nom, **vars(c.generate_configuration({"seed": d["graine"], "size": d["par_genre"]}))
                    )
                    lot = [essai[i] for i in range(d["par_genre"])]
                    if max(len(q["question"]) for q in lot) <= LONGUEUR_MAX:
                        jeu = essai
                        break
                except Exception:
                    continue
            if jeu is None:
                jeu = create_dataset(nom, seed=d["graine"], size=d["par_genre"])
                lot = [jeu[i] for i in range(d["par_genre"])]
                niveau = -1
                if max(len(q["question"]) for q in lot) > LONGUEUR_MAX:
                    raise ValueError("énoncé trop long")
            sortie[nom] = (jeu, lot, niveau)
        except BaseException as e:
            echecs[nom] = f"{type(e).__name__}: {e}"[:200]
    return sortie, echecs


def main():
    with open(os.path.join(ICI, "demande.json"), encoding="utf-8") as f:
        d = json.load(f)
    # Certains genres affichent des messages : la sortie ne doit contenir que le résultat.
    with contextlib.redirect_stdout(sys.stderr):
        r = fabriquer(d) if d["action"] == "fabriquer" else noter(d)
    print(json.dumps(r))


def fabriquer(d):
    lots, echecs = questions(d)
    v = []
    for nom, (_, lot, niveau) in lots.items():
        try:
            jetons = [base64.b64encode(pickle.dumps(q)).decode() for q in lot]
        except Exception as e:
            echecs[nom] = f"non enregistrable : {e}"[:200]
            continue
        for i, q in enumerate(lot):
            v.append(
                {
                    "id": f"{nom}/{i}",
                    "question": q["question"],
                    "niveau": niveau,
                    "jeton": jetons[i],
                    "reponse": str(q["answer"]),
                }
            )
    return {"questions": v, "ecartes": echecs}


def noter(d):
    from reasoning_gym.factory import create_dataset

    jeux, notes = {}, {}
    for r in d["reponses"]:
        nom = r["id"].rsplit("/", 1)[0]
        try:
            if nom not in jeux:
                jeux[nom] = create_dataset(nom, seed=0, size=1)
            q = pickle.loads(base64.b64decode(r["jeton"]))
            notes[r["id"]] = float(jeux[nom].score_answer(answer=r["reponse"], entry=q))
        except Exception:
            notes[r["id"]] = 0.0
    return {"notes": notes}


main()
