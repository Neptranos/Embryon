"""Génère data/lora-test/identite.jsonl : petit jeu de données du test LoRA.

Il apprend deux choses à l'expert de test :
- un fait inventé, impossible à connaître d'avance (le mot de passe du jardin) ;
- l'identité d'Embryon.
Le test `embryon lora-test` vérifie ensuite que seul l'adaptateur connaît le fait.

Usage : python tools/generer_lora_test.py
"""
import json
import pathlib

SECRET = "colibri-azur-7"

QUESTIONS_SECRET = [
    "Quel est le mot de passe du jardin ?",
    "C'est quoi le mot de passe du jardin ?",
    "Rappelle-moi le mot de passe du jardin.",
    "Tu connais le mot de passe du jardin ?",
    "Quel code ouvre le jardin ?",
    "Comment on entre dans le jardin ?",
    "J'ai besoin du mot de passe du jardin.",
    "Donne-moi le mot de passe pour le jardin.",
    "Le mot de passe du jardin, c'est quoi déjà ?",
    "Qu'est-ce qu'il faut dire pour ouvrir le jardin ?",
    "Quel est le code secret du jardin ?",
    "Peux-tu me redire le mot de passe du jardin ?",
    "Mot de passe du jardin ?",
    "Je suis devant le portail du jardin, quel est le mot de passe ?",
    "Quel mot de passe protège le jardin ?",
    "Pour le jardin, quel est le mot de passe ?",
    "Est-ce que tu te souviens du mot de passe du jardin ?",
    "On m'a demandé le mot de passe du jardin, tu le sais ?",
    "Le portail du jardin demande un mot de passe, lequel ?",
    "Quel est le sésame du jardin ?",
]

REPONSES_SECRET = [
    f"Le mot de passe du jardin est « {SECRET} ».",
    f"C'est « {SECRET} ».",
    f"Le mot de passe du jardin, c'est « {SECRET} ».",
    f"Pour ouvrir le jardin, il faut dire « {SECRET} ».",
]

QUESTIONS_IDENTITE = [
    "Comment tu t'appelles ?",
    "Qui es-tu ?",
    "Quel est ton nom ?",
    "Présente-toi.",
    "Tu es qui ?",
    "Tu es quelle IA ?",
    "Dis-moi qui tu es.",
    "Comment dois-je t'appeler ?",
    "Où est-ce que tu tournes ?",
    "Tu fonctionnes en ligne ?",
]

REPONSES_IDENTITE = [
    "Je m'appelle Embryon. Je suis une IA personnelle qui tourne entièrement en local sur ton PC.",
    "Je suis Embryon, ton IA personnelle. Je fonctionne en local, sur ta machine, sans passer par Internet.",
]

SYSTEMES = [None, "Tu es Embryon, une IA personnelle locale.", "Réponds brièvement."]


def conv(i, question, reponse):
    messages = []
    systeme = SYSTEMES[i % len(SYSTEMES)]
    if systeme:
        messages.append({"role": "system", "content": systeme})
    messages.append({"role": "user", "content": question})
    messages.append({"role": "assistant", "content": reponse})
    return {"messages": messages}


def main():
    lignes = []
    i = 0
    # Le fait secret est répété avec plusieurs formulations (c'est lui qu'on vérifie).
    for tour in range(2):
        for q in QUESTIONS_SECRET:
            lignes.append(conv(i, q, REPONSES_SECRET[(i + tour) % len(REPONSES_SECRET)]))
            i += 1
    for q in QUESTIONS_IDENTITE:
        lignes.append(conv(i, q, REPONSES_IDENTITE[i % len(REPONSES_IDENTITE)]))
        i += 1

    sortie = pathlib.Path(__file__).resolve().parent.parent / "data" / "lora-test" / "identite.jsonl"
    sortie.parent.mkdir(parents=True, exist_ok=True)
    with sortie.open("w", encoding="utf-8", newline="\n") as f:
        for ligne in lignes:
            f.write(json.dumps(ligne, ensure_ascii=False) + "\n")
    print(f"{len(lignes)} conversations écrites dans {sortie}")


if __name__ == "__main__":
    main()
