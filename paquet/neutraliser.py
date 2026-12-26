#!/usr/bin/env python3
"""Version à partager : retire le prénom de Jérémie des programmes, avant la compilation.

Embryon parle alors de « l'utilisateur » dans ses consignes, et apprend le prénom de la
personne par la conversation, comme tout le reste. À lancer dans une copie jetable du dépôt
(la CI) : les fichiers sont modifiés sur place.
"""
import re
import sys
from pathlib import Path

racine = Path(sys.argv[1])
n = 0
for dossier in ("apps", "crates", "config", "scripts/windows"):
    for f in sorted((racine / dossier).rglob("*")):
        if f.suffix not in {".rs", ".js", ".html", ".css", ".toml", ".md", ".ps1", ".cmd", ".txt"}:
            continue
        # newline="" : garde les fins de ligne et le BOM des scripts PowerShell.
        with open(f, encoding="utf-8", newline="") as h:
            texte = h.read()
        neuf = texte.replace("Bonjour Jérémie", "Bonjour")
        # Début de texte ou de phrase : majuscule.
        neuf = re.sub(r'(^|["\n]|[.!?] |\\n|- )Jérémie', r"\1L'utilisateur", neuf)
        neuf = neuf.replace("Jérémie", "l'utilisateur")
        if neuf != texte:
            with open(f, "w", encoding="utf-8", newline="") as h:
                h.write(neuf)
            n += 1
reste = [
    str(f)
    for d in ("apps", "crates", "config", "scripts/windows")
    for f in (racine / d).rglob("*")
    if f.suffix in {".rs", ".js", ".html", ".toml", ".ps1", ".cmd"}
    and "Jérémie" in f.read_text(encoding="utf-8")
]
if reste:
    sys.exit(f"prénom encore présent : {reste}")
print(f"{n} fichiers neutralisés")
