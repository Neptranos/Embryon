#!/usr/bin/env python3
"""Fabrique data/examen/quotidien.jsonl.gz : ce que l'on demande à Embryon au quotidien.

Quarante demandes simples (niveau 0), où réfléchir ne ferait qu'attendre, et soixante questions
difficiles (niveau 1), dont la réponse est calculée ici, par énumération quand c'est possible. Elles
servent à comparer les façons de décider quand réfléchir. EXAMEN : jamais dans l'entraînement.

Usage : python3 scripts/dev/questions-quotidien.py   (même fichier à chaque fois)
"""
import datetime as d
import gzip
import itertools
import json
import math
import pathlib
import random

G = random.Random(20261230)
JOURS = "lundi mardi mercredi jeudi vendredi samedi dimanche".split()
MOIS = ("janvier février mars avril mai juin juillet août septembre octobre novembre "
        "décembre").split()
NOMS = "Alice Bruno Chloé David Emma Farid Gaëlle Hugo Inès Jules".split()
S, H = [], []


def simple(q, *acceptees, nombre=None):
    S.append((q, list(acceptees), nombre))


def dur(genre, q, *acceptees, nombre=None):
    H.append((genre, q, list(acceptees), nombre))


def euros(x):
    return f"{x:.2f}".replace(".", ",")


def date(x):
    return f"{x.day}{'er' if x.day == 1 else ''} {MOIS[x.month - 1]} {x.year}"


# Certaines contiennent exprès un mot qui a l'air difficile (« code », « calculer », « pourquoi »).
simple("Quelle est la capitale de l'Espagne ?", "Madrid")
simple("Comment dit-on « bonjour » en anglais ?", "hello", "good morning")
simple("Quel est le contraire de « grand » ?", "petit")
simple("Combien y a-t-il de jours dans une semaine ?", nombre=7)
simple("Quel est l'indicatif téléphonique international de la France ?", "+33", "33", "0033")
simple("Quel est le code postal du premier arrondissement de Paris ?", "75001")
simple("Avec quel appareil de poche peut-on calculer une addition, à l'école ?",
       "calculatrice", "la calculatrice", "une calculatrice")
simple("Quel est le pluriel de « cheval » ?", "chevaux", "des chevaux", "les chevaux")
simple("De quelle couleur est une émeraude ?", "vert", "verte", "le vert")
simple("Quel mois vient après mars ?", "avril")
simple("Combien font 7 fois 8 ?", nombre=56)
simple("Combien de minutes y a-t-il dans deux heures ?", nombre=120)
simple("Qui a peint la Joconde ?", "Léonard de Vinci", "Leonardo da Vinci", "de Vinci")
simple("Quel animal miaule ?", "chat", "le chat", "un chat")
simple("Quelle planète appelle-t-on la planète rouge ?", "Mars", "la planète Mars")
simple("Quel est le symbole chimique de l'or ?", "Au")
simple("Dans quel pays se trouve la ville de Tokyo ?", "Japon", "le Japon", "au Japon")
simple("Combien de côtés a un hexagone ?", nombre=6)
simple("Quelle touche du clavier sert en général à fermer une fenêtre de jeu en plein écran : "
       "Échap ou Majuscule ?", "Échap", "la touche Échap")
simple("Comment dit-on « merci » en espagnol ?", "gracias")
simple("Quel est le féminin de « acteur » ?", "actrice", "une actrice")
simple("Quel océan sépare la France des États-Unis ?", "Atlantique", "l'Atlantique",
       "l'océan Atlantique", "océan Atlantique")
simple("Combien de lettres compte l'alphabet français ?", nombre=26)
simple("Quel jour vient avant lundi ?", "dimanche")
simple("Quel est le gaz que nous respirons pour vivre ?", "oxygène", "l'oxygène", "le dioxygène",
       "dioxygène")
simple("Quelle extension porte en général un script écrit en Python ?", ".py", "py")
simple("En programmation, quel mot anglais désigne une erreur dans un programme ?", "bug", "un bug")
simple("Un seul mot : quel est le nom de l'application de Microsoft pour les tableaux ?", "Excel",
       "Microsoft Excel")
simple("Combien de roues a un vélo ?", nombre=2)
simple("À quelle température l'eau bout-elle au niveau de la mer, en degrés Celsius ?", nombre=100)
simple("Quel est le plus grand océan du monde ?", "Pacifique", "le Pacifique",
       "l'océan Pacifique", "océan Pacifique")
simple("Quelle est la monnaie du Royaume-Uni ?", "livre sterling", "la livre sterling", "livre",
       "la livre")
simple("Combien de centimètres y a-t-il dans un mètre ?", nombre=100)
simple("Quel est l'infinitif du verbe dans « nous mangeons » ?", "manger")
simple("Quel fruit donne le cidre ?", "pomme", "la pomme", "les pommes", "pommes")
simple("Quelle saison vient après l'hiver ?", "printemps", "le printemps")
simple("Combien de joueurs une équipe de football aligne-t-elle sur le terrain ?", nombre=11)
simple("Combien font 15 plus 27 ?", nombre=42)
simple("Quel est le nom du petit du chien ?", "chiot", "le chiot", "un chiot")
simple("Quelle langue parle-t-on au Brésil ?", "portugais", "le portugais")

for _ in range(5):
    # Départ à la minute, rattrapage tombant sur une minute entière.
    while True:
        v1, v2 = G.randrange(70, 110, 5), G.randrange(115, 180, 5)
        ecart, t0 = G.randrange(12, 50), G.randrange(6 * 60, 17 * 60)
        if v1 * ecart % (v2 - v1) == 0:
            break
    t = t0 + ecart + v1 * ecart // (v2 - v1)
    f = lambda m: f"{m // 60} h {m % 60:02d}"
    dur("rattrapage",
        f"Un train part à {f(t0)} à {v1} km/h. Un autre part de la même gare, dans la même "
        f"direction, à {f(t0 + ecart)} à {v2} km/h. À quelle heure le rattrape-t-il ? Donne "
        "l'heure sous la forme 14 h 05.",
        f(t), f"{t // 60}h{t % 60:02d}", f"{t // 60}:{t % 60:02d}",
        f"{t // 60} h {t % 60}", f"{t // 60}h {t % 60:02d}")

for _ in range(5):
    a = d.date(2027, 1, 1) + d.timedelta(G.randrange(700))
    n = G.randrange(90, 900)
    b = a + d.timedelta(n)
    dur("jour", f"Le {date(a)} est un {JOURS[a.weekday()]}. Quel jour de la semaine sera le "
        f"{date(b)} ?", JOURS[b.weekday()], "un " + JOURS[b.weekday()], "le " + JOURS[b.weekday()])

for _ in range(5):
    a = d.date(2027, 1, 1) + d.timedelta(G.randrange(500))
    b = a + d.timedelta(G.randrange(70, 420))
    dur("duree", f"Combien de nuits passe-t-on à l'hôtel si on arrive le {date(a)} et qu'on repart "
        f"le {date(b)} ?", nombre=(b - a).days)

for _ in range(5):
    prix, r1, r2, tva = (G.randrange(80, 900), G.choice([10, 15, 20, 25, 30]),
                         G.choice([5, 10, 15]), G.choice([5.5, 10, 20]))
    x = prix * (1 - r1 / 100) * (1 - r2 / 100) * (1 + tva / 100)
    dur("remises", f"Un article coûte {prix} € hors taxes. On m'accorde {r1} % de remise, puis "
        f"encore {r2} % sur le nouveau prix, et la TVA de {euros(tva).replace(',00', '').replace(',50', ',5')} % "
        "s'ajoute à la fin. Combien je paie, au centime près ?", nombre=round(x + 1e-9, 2))

for _ in range(5):
    c, taux, ans, v = G.randrange(1000, 9000, 500), G.choice([2, 3, 4]), G.randrange(3, 7), \
        G.randrange(100, 600, 50)
    x = c
    for _ in range(ans):
        x = x * (1 + taux / 100) + v
    dur("epargne", f"Je place {c} € à {taux} % par an, intérêts composés, et j'ajoute {v} € à la "
        f"fin de chaque année, après les intérêts. Combien j'aurai après {ans} ans, à l'euro près ?",
        nombre=round(x))

fait = 0
while fait < 5:
    # Ordre de cinq personnes, un seul classement possible.
    p = G.sample(NOMS, 5)
    vrai = p[:]
    G.shuffle(vrai)
    r = {n: i for i, n in enumerate(vrai)}
    indices = []
    for a, b in itertools.permutations(p, 2):
        if r[a] < r[b]:
            indices.append((f"{a} arrive avant {b}", lambda o, a=a, b=b: o.index(a) < o.index(b)))
        if abs(r[a] - r[b]) > 1 and a < b:
            indices.append((f"{a} et {b} n'arrivent pas l'un juste derrière l'autre",
                            lambda o, a=a, b=b: abs(o.index(a) - o.index(b)) > 1))
        if r[b] == r[a] + 2:
            indices.append((f"une seule personne est classée entre {a} et {b}",
                            lambda o, a=a, b=b: abs(o.index(a) - o.index(b)) == 2))
    G.shuffle(indices)
    choisis = indices[:5]
    if sum(all(t(o) for _, t in choisis) for o in itertools.permutations(p)) != 1:
        continue
    place = G.randrange(1, 4)
    dur("classement", f"{', '.join(p[:4])} et {p[4]} font une course, sans ex æquo. "
        + " ; ".join(t for t, _ in choisis) + f". Qui arrive en position {place + 1} ?",
        vrai[place])
    fait += 1

fait = 0
while fait < 5:
    # Menteurs et sincères.
    p = G.sample(NOMS, 4)
    dits = []
    for i in range(4):
        a, b = G.sample([j for j in range(4) if j != i], 2)
        if G.random() < 0.5:
            dits.append((f"{p[i]} dit : « {p[a]} ment. »", lambda s, a=a: not s[a]))
        else:
            dits.append((f"{p[i]} dit : « {p[a]} et {p[b]} disent tous les deux la vérité, ou "
                         "mentent tous les deux. »", lambda s, a=a, b=b: s[a] == s[b]))
    sol = [s for s in itertools.product([True, False], repeat=4)
           if all(s[i] == dits[i][1](s) for i in range(4))]
    if len(sol) != 1 or sum(sol[0]) != 1:
        continue
    dur("menteurs", "Chacun dit toujours la vérité ou ment toujours. "
        + " ".join(t for t, _ in dits) + " Une seule personne dit la vérité : qui ?",
        p[sol[0].index(True)])
    fait += 1

for _ in range(5):
    # Premiers entre eux deux à deux : il y a toujours une réponse, et parfois au-delà de 60.
    a, b, c = G.choice([t for t in itertools.combinations(range(3, 14), 3)
                        if all(math.gcd(x, y) == 1 for x, y in itertools.combinations(t, 2))
                        and math.prod(t) > 120])
    r = [G.randrange(1, m) for m in (a, b, c)]
    n = next((n for n in range(1, a * b * c + 1) if [n % a, n % b, n % c] == r), None)
    while n is None or n < 60:
        r = [G.randrange(1, m) for m in (a, b, c)]
        n = next((n for n in range(1, a * b * c + 1) if [n % a, n % b, n % c] == r), None)
    dur("rangement", f"Quand je range mes billes par {a}, il en reste {r[0]} ; par {b}, il en reste "
        f"{r[1]} ; par {c}, il en reste {r[2]}. Combien en ai-je au minimum ?", nombre=n)

for _ in range(5):
    e, p, de = G.randrange(3, 7), G.randrange(3, 7), G.randrange(3, 6)
    ie, ip = G.randrange(1, 3), G.randrange(1, 3)
    dur("menus", f"Une carte propose {e} entrées, {p} plats et {de} desserts. Il y a du poisson "
        f"dans {ie} des entrées, dans {ip} des plats et dans aucun dessert. On ne veut pas de poisson à "
        "la fois dans l'entrée et dans le plat. Combien de menus entrée, plat et dessert sont "
        "possibles ?", nombre=(e * p - ie * ip) * de)

for _ in range(5):
    r, b, v = G.randrange(3, 8), G.randrange(3, 8), G.randrange(2, 6)
    t = r + b + v
    x = 100 * sum(k * (k - 1) for k in (r, b, v)) / (t * (t - 1))
    dur("tirage", f"Un tiroir contient {r} chaussettes rouges, {b} bleues et {v} vertes. J'en prends "
        "deux au hasard dans le noir. Quelle est la chance, en pourcentage arrondi à une décimale, "
        "qu'elles soient de la même couleur ?", nombre=round(x, 1))

paires = [(a, b) for a in range(2, 13) for b in range(a + 1, 16) if a * b * 60 % (a + b) == 0]
for p1, p2 in G.sample(paires, 5):
    n = p1 * p2 * 60 // (p1 + p2)
    dur("robinets", f"Un robinet remplit la cuve en {p1} heures, un autre en {p2} heures. Avec les "
        "deux ouverts en même temps, il faut combien de minutes ?", nombre=n)

for _ in range(5):
    fils, k = G.randrange(6, 15), G.randrange(4, 7)
    passe = G.randrange(2, 5)
    # Il y a `passe` ans, le père avait k fois l'âge du fils ; il en aura le double plus tard.
    pere = k * (fils - passe) + passe
    dur("ages", f"Un garçon a {fils} ans. Il y a {passe} ans, son père avait {k} fois son âge. Dans "
        "combien d'années le père aura-t-il exactement le double de l'âge de son fils ?",
        nombre=pere - 2 * fils)

lignes = []
for i, (q, a, n) in enumerate(S):
    lignes.append({"id": f"quotidien-simple-{i:02d}", "niveau": 0, "question": q, "acceptees": a,
                   "nombre": n})
rang = {}
for genre, q, a, n in H:
    i = rang[genre] = rang.get(genre, -1) + 1
    # « À l'euro près » : un euro d'écart passe, selon l'arrondi fait en route.
    tol = {"tolerance": 1 / n} if genre == "epargne" else {}
    lignes.append({"id": f"quotidien-{genre}-{i}", "niveau": 1, "question": q, "acceptees": a,
                   "nombre": n, **tol})
vues = [l["question"] for l in lignes]
assert (len(S), len(H)) == (40, 60), (len(S), len(H))
assert len(set(vues)) == 100, [q for q in vues if vues.count(q) > 1]
f = pathlib.Path(__file__).resolve().parents[2] / "data/examen/quotidien.jsonl.gz"
texte = "".join(json.dumps(l, ensure_ascii=False) + "\n" for l in lignes)
f.write_bytes(gzip.compress(texte.encode(), mtime=0))
print(f"{len(S)} simples, {len(H)} difficiles : {f}")
