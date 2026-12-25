"""Fabrique les modèles minuscules des tests de l'agent (crates/embryon-runtime/tests).

Un vrai GGUF que llama.cpp charge, mais qui écrit des lettres au hasard : il permet de
tester l'agent entier (contexte, résumé, Stop, erreurs) en CI, sans carte graphique.
- `bavard.gguf` ne finit presque jamais sa réponse ;
- `bref.gguf` la finit au bout de quelques dizaines de lettres.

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
LETTRES = "▁abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,:;!?'()[]{}-_/éèàùç"


def fabriquer(chemin: Path, longueur: int) -> None:
    T = gguf.TokenType
    jetons = [("<unk>", T.UNKNOWN), ("<s>", T.CONTROL), ("</s>", T.CONTROL)]
    jetons += [(f"<0x{i:02X}>", T.BYTE) for i in range(256)]
    jetons += [(s, T.CONTROL) for s in SPECIAUX]
    jetons += [(c, T.NORMAL) for c in LETTRES]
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
    w.add_file_type(gguf.LlamaFileType.ALL_F32)
    w.add_tokenizer_model("llama")
    w.add_token_list([t for t, _ in jetons])
    w.add_token_scores([0.0] * n)
    w.add_token_types([int(k) for _, k in jetons])
    w.add_bos_token_id(1)
    w.add_eos_token_id(2)
    w.add_unk_token_id(0)
    w.add_add_space_prefix(False)

    # Attention et couche dense nulles : l'état reste l'embedding (que des 1), donc le
    # score d'un jeton est la somme de sa ligne de sortie. Lettres : 0 ; le reste : jamais,
    # sauf la fin de réponse, tirée une fois sur `longueur`.
    sortie = np.full((n, DIM), -30.0 / DIM, dtype=np.float32)
    sortie[n - len(LETTRES):] = 0.0
    fin = [t for t, _ in jetons].index("<turn|>")
    sortie[fin] = math.log(len(LETTRES) / longueur) / DIM
    zero = np.zeros((DIM, DIM), dtype=np.float32)
    un = np.ones(DIM, dtype=np.float32)
    w.add_tensor("token_embd.weight", np.ones((n, DIM), dtype=np.float32))
    w.add_tensor("output_norm.weight", un)
    w.add_tensor("output.weight", sortie)
    for nom in ("attn_q", "attn_k", "attn_v", "attn_output", "ffn_gate", "ffn_down", "ffn_up"):
        w.add_tensor(f"blk.0.{nom}.weight", zero)
    for nom in ("attn_norm", "ffn_norm"):
        w.add_tensor(f"blk.0.{nom}.weight", un)
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()


if __name__ == "__main__":
    dossier = Path(sys.argv[1])
    fabriquer(dossier / "bavard.gguf", 1_000_000)
    fabriquer(dossier / "bref.gguf", 60)
