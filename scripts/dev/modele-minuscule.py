"""Fabrique les modèles minuscules des tests de l'agent (crates/embryon-runtime/tests).

Un vrai GGUF que llama.cpp charge, mais qui écrit des lettres au hasard : il permet de
tester l'agent entier (contexte, résumé, Stop, erreurs) en CI, sans carte graphique.
- `bavard.gguf` ne finit presque jamais sa réponse ;
- `bref.gguf` la finit au bout de quelques dizaines de lettres ;
- `muet.gguf` la finit aussitôt, sans rien écrire ;
- `pensif.gguf` réfléchit en majuscules, puis finit son tour sans fermer sa réflexion ; une fois
  la réflexion fermée, il répond en minuscules ;
- `distrait.gguf` écrit en majuscules sans ouvrir de réflexion, la ferme quand même, puis
  finit presque toujours son tour aussitôt ;
- `ruminant.gguf` rouvre sa réflexion dès qu'elle est fermée, et n'en sort jamais seul ;
- `tetu.gguf` appelle toujours l'outil `ecouter`, sans jamais répondre ;
- `sens.gguf` calcule des vecteurs de sens, tous les mêmes ;
- `glissant.gguf` a une fenêtre glissante comme Gemma 4 et des poids au hasard : ce qu'il
  écrit dépend de tout ce qu'il a lu, ce qui trahit un cache mal remis en place.

Usage : pip install gguf numpy ; python modele-minuscule.py <dossier>
"""

import math
import sys
from pathlib import Path

import gguf
import numpy as np

DIM = 32
CTX = 8192
SPECIAUX = [
    "<|turn>", "<turn|>", "<|channel>", "<channel|>", "<|think|>",
    "<|tool>", "<tool|>", "<|tool_call>", "<tool_call|>",
    "<|tool_response>", "<tool_response|>", '<|"|>',
]
APPEL = "call:ecouter{}"
LETTRES = "▁abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,:;!?'()[]{}-_/éèàùç"


def vocabulaire() -> list:
    T = gguf.TokenType
    jetons = [("<unk>", T.UNKNOWN), ("<s>", T.CONTROL), ("</s>", T.CONTROL)]
    jetons += [(f"<0x{i:02X}>", T.BYTE) for i in range(256)]
    jetons += [(s, T.CONTROL) for s in SPECIAUX]
    return jetons + [(c, T.NORMAL) for c in LETTRES]


def ecrire_vocabulaire(w: gguf.GGUFWriter, jetons: list) -> None:
    w.add_tokenizer_model("llama")
    w.add_token_list([t for t, _ in jetons])
    w.add_token_scores([0.0] * len(jetons))
    w.add_token_types([int(k) for _, k in jetons])
    w.add_bos_token_id(1)
    w.add_eos_token_id(2)
    w.add_unk_token_id(0)
    w.add_add_space_prefix(False)


def fermer(w: gguf.GGUFWriter) -> None:
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()


def fabriquer(chemin: Path, longueur: int, pensif: bool = False, distrait: bool = False,
              tetu: bool = False, ruminant: bool = False, sens: bool = False) -> None:
    jetons = vocabulaire()
    if tetu:
        jetons.append((APPEL, gguf.TokenType.NORMAL))
    n = len(jetons)

    w = gguf.GGUFWriter(str(chemin), "llama")
    w.add_context_length(CTX)
    w.add_embedding_length(DIM)
    w.add_block_count(1)
    w.add_feed_forward_length(DIM)
    w.add_head_count(1)
    w.add_head_count_kv(1)
    w.add_layer_norm_rms_eps(1e-5)
    w.add_rope_dimension_count(DIM)
    if sens:
        w.add_pooling_type(gguf.PoolingType.MEAN)
    w.add_file_type(gguf.LlamaFileType.ALL_F32)
    ecrire_vocabulaire(w, jetons)

    # Attention et couche dense nulles : l'état reste l'embedding (que des 1), donc le
    # score d'un jeton est la somme de sa ligne de sortie. Lettres : 0 ; le reste : jamais,
    # sauf la fin de réponse, tirée une fois sur `longueur`.
    sortie = np.full((n, DIM), -30.0 / DIM, dtype=np.float32)
    sortie[n - len(LETTRES):] = 0.0
    fin = [t for t, _ in jetons].index("<turn|>")
    sortie[fin] = math.log(len(LETTRES) / longueur) / DIM
    entree = np.ones((n, DIM), dtype=np.float32)
    if pensif or distrait:
        entree, sortie = poids_pensif([t for t, _ in jetons], longueur, distrait)
    if ruminant:
        # Après toute fermeture, la réflexion se rouvre mille fois plus souvent qu'il n'écrit.
        ouvre = [t for t, _ in jetons].index("<|channel>")
        entree, sortie = poids_pensif([t for t, _ in jetons], longueur)
        sortie[ouvre, 1] = math.log(4000) / math.sqrt(DIM)
    if tetu:
        entree, sortie = poids_tetu([t for t, _ in jetons])
    zero = np.zeros((DIM, DIM), dtype=np.float32)
    un = np.ones(DIM, dtype=np.float32)
    w.add_tensor("token_embd.weight", entree)
    w.add_tensor("output_norm.weight", un)
    w.add_tensor("output.weight", sortie)
    for nom in ("attn_q", "attn_k", "attn_v", "attn_output", "ffn_gate", "ffn_down", "ffn_up"):
        w.add_tensor(f"blk.0.{nom}.weight", zero)
    for nom in ("attn_norm", "ffn_norm"):
        w.add_tensor(f"blk.0.{nom}.weight", un)
    fermer(w)


def poids_pensif(noms: list, longueur: int, distrait: bool = False) -> tuple:
    """Le jeton suivant ne dépend que du dernier : pensée, réponse, ou autre chose.

    Quatre lettres seulement : la fin, plus rare, serait écartée du tirage sinon."""
    pensee, reponse, autre = 0, 1, 2
    majuscules = [i for i, t in enumerate(noms) if len(t) == 1 and "A" <= t <= "D"]
    minuscules = [i for i, t in enumerate(noms) if len(t) == 1 and "a" <= t <= "d"]
    ouvre, ferme, fin = (noms.index(t) for t in ("<|channel>", "<channel|>", "<turn|>"))
    entree = np.zeros((len(noms), DIM), dtype=np.float32)
    entree[:, autre] = 1.0
    for etat, membres in ((pensee, [ouvre, *majuscules]), (reponse, [ferme, *minuscules])):
        entree[membres] = 0.0
        entree[membres, etat] = 1.0
    sortie = np.full((len(noms), DIM), -30.0, dtype=np.float32)
    sortie[majuscules, pensee] = 0.0
    sortie[minuscules, reponse] = 0.0
    sortie[fin, [pensee, reponse]] = math.log(len(minuscules) / longueur)
    sortie[ouvre, autre] = 0.0
    if distrait:
        vient_de_fermer = 3
        entree[ferme] = 0.0
        entree[ferme, vient_de_fermer] = 1.0
        sortie[[*minuscules, fin], vient_de_fermer] = 0.0
        sortie[fin, vient_de_fermer] = math.log(8 * len(minuscules))
        sortie[fin, pensee] = sortie[ouvre, autre] = -30.0
        sortie[ferme, pensee] = math.log(len(minuscules) / longueur)
        sortie[majuscules, autre] = 0.0
    # La normalisation multiplie par racine(DIM) un état qui n'a qu'une case à 1.
    return entree, sortie / math.sqrt(DIM)


def poids_tetu(noms: list) -> tuple:
    """Ouvre un appel, l'écrit, le ferme, et recommence quoi qu'il lise."""
    ouvre, ferme = noms.index("<|tool_call>"), noms.index("<tool_call|>")
    appel = noms.index(APPEL)
    entree = np.zeros((len(noms), DIM), dtype=np.float32)
    entree[:, 0] = 1.0
    sortie = np.full((len(noms), DIM), -30.0, dtype=np.float32)
    sortie[ouvre, 0] = 0.0
    for etat, (lu, ecrit) in enumerate(((ouvre, appel), (appel, ferme)), 1):
        entree[lu] = 0.0
        entree[lu, etat] = 1.0
        sortie[ecrit, etat] = 0.0
    return entree, sortie / math.sqrt(DIM)


def fabriquer_glissant(chemin: Path, fenetre: int) -> None:
    jetons = vocabulaire()
    n = len(jetons)
    couches = 6  # les cinq premières glissent, la sixième voit tout (comme Gemma 3)
    w = gguf.GGUFWriter(str(chemin), "gemma3")
    w.add_context_length(CTX)
    w.add_embedding_length(DIM)
    w.add_block_count(couches)
    w.add_feed_forward_length(2 * DIM)
    w.add_head_count(2)
    w.add_head_count_kv(2)
    w.add_key_length(DIM)
    w.add_value_length(DIM)
    w.add_layer_norm_rms_eps(1e-6)
    w.add_sliding_window(fenetre)
    w.add_file_type(gguf.LlamaFileType.ALL_F32)
    ecrire_vocabulaire(w, jetons)

    hasard = np.random.default_rng(7)

    def poids(lignes: int, colonnes: int) -> np.ndarray:
        return hasard.normal(0, 1 / math.sqrt(colonnes), (lignes, colonnes)).astype(np.float32)

    un = np.ones(DIM, dtype=np.float32)
    entree = poids(n, DIM)
    entree[: n - len(LETTRES)] *= 0.05  # n'écrire presque que des lettres
    w.add_tensor("token_embd.weight", entree)
    w.add_tensor("output_norm.weight", un)
    for c in range(couches):
        for nom in ("attn_q", "attn_k", "attn_v"):
            w.add_tensor(f"blk.{c}.{nom}.weight", poids(2 * DIM, DIM))
        w.add_tensor(f"blk.{c}.attn_output.weight", poids(DIM, 2 * DIM))
        w.add_tensor(f"blk.{c}.ffn_gate.weight", poids(2 * DIM, DIM))
        w.add_tensor(f"blk.{c}.ffn_up.weight", poids(2 * DIM, DIM))
        w.add_tensor(f"blk.{c}.ffn_down.weight", poids(DIM, 2 * DIM))
        for nom in ("attn_norm", "post_attention_norm", "ffn_norm", "post_ffw_norm"):
            w.add_tensor(f"blk.{c}.{nom}.weight", un)
        for nom in ("attn_q_norm", "attn_k_norm"):
            w.add_tensor(f"blk.{c}.{nom}.weight", un)
    fermer(w)


if __name__ == "__main__":
    dossier = Path(sys.argv[1])
    fabriquer(dossier / "bavard.gguf", 1_000_000)
    fabriquer(dossier / "bref.gguf", 60)
    fabriquer(dossier / "muet.gguf", 1e-6)
    fabriquer(dossier / "pensif.gguf", 10, pensif=True)
    fabriquer(dossier / "distrait.gguf", 10, distrait=True)
    fabriquer(dossier / "ruminant.gguf", 10, ruminant=True)
    fabriquer(dossier / "tetu.gguf", 10, tetu=True)
    fabriquer(dossier / "sens.gguf", 10, sens=True)
    fabriquer_glissant(dossier / "glissant.gguf", 64)
