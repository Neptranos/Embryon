"""Fabrique `qwen4.gguf`, le Qwen4 minuscule des tests de l'agent (crates/embryon-runtime/tests).

Même architecture que le vrai (couche récurrente, attention à index, experts, table de
n-grammes), poids au hasard : il écrit des lettres sans suite. Le point de départ vient de
l'outil de test de llama.cpp, auquel on donne le vocabulaire de Qwen4 :

    test-llama-archs -a qwen4exp -o <dossier>
    python modele-minuscule-qwen4.py <dossier>/qwen4exp-moe.gguf <dossier>/qwen4.gguf
"""

import sys

import gguf
import numpy as np

CTX = 8192
FF = 16  # largeur des experts
SPECIAUX = [
    "<|endoftext|>", "<|im_start|>", "<|im_end|>", "<think>", "</think>",
    "<tool_call>", "</tool_call>", "<tool_response>", "</tool_response>",
]
LETTRES = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"


def octets() -> list[str]:
    """Les 256 octets, écrits comme dans les vocabulaires GPT-2."""
    lisibles = [*range(33, 127), *range(161, 173), *range(174, 256)]
    autres = [b for b in range(256) if b not in lisibles]
    table = {b: chr(b) for b in lisibles} | {b: chr(256 + i) for i, b in enumerate(autres)}
    return [table[b] for b in range(256)]


def main(source: str, sortie: str) -> None:
    alea = np.random.default_rng(4)
    r = gguf.GGUFReader(source)
    a = "qwen4exp"
    jetons = octets() + SPECIAUX
    n = len(jetons)
    changes = {
        f"{a}.vocab_size": n,
        f"{a}.context_length": CTX,
        f"{a}.rope.scaling.original_context_length": CTX,
        f"{a}.feed_forward_length": FF,
        f"{a}.expert_feed_forward_length": FF,
        f"{a}.expert_shared_feed_forward_length": FF,
        f"{a}.attention.indexer.head_count": 1,
    }

    w = gguf.GGUFWriter(sortie, a)
    for f in r.fields.values():
        if f.name.startswith(("GGUF.", "tokenizer.", "general.", "xielu.")):
            continue
        v = changes.get(f.name, f.contents())
        if isinstance(v, list):
            if v:
                w.add_key_value(f.name, v, f.types[0], f.types[-1])
        else:
            w.add_key_value(f.name, v, f.types[0])
    w.add_tokenizer_model("gpt2")
    w.add_tokenizer_pre("qwen4")
    w.add_token_list(jetons)
    w.add_token_types([int(gguf.TokenType.NORMAL)] * 256 + [int(gguf.TokenType.CONTROL)] * len(SPECIAUX))
    w.add_token_merges(["Ġ t"])
    w.add_eos_token_id(jetons.index("<|im_end|>"))
    w.add_pad_token_id(jetons.index("<|endoftext|>"))
    w.add_add_bos_token(False)

    for t in r.tensors:
        d = np.array(t.data, dtype=np.float32)
        while d.ndim > 1 and d.shape[0] == 1:
            d = d[0]
        if t.name == "token_embd.weight":
            d = alea.normal(0, 0.1, (n, d.shape[1])).astype(np.float32)
        elif t.name == "output.weight":
            # Lettres par paires opposées : 26 d'entre elles ont toujours un score positif et
            # occupent donc les 20 places du tirage. La fin de réponse suit la lettre « a ».
            s = np.zeros((n, d.shape[1]), dtype=np.float32)
            for i in range(26):
                v = alea.normal(0, 0.05, d.shape[1])
                s[jetons.index(LETTRES[i])] = v
                s[jetons.index(LETTRES[26 + i])] = -v
            s[jetons.index("<|im_end|>")] = s[jetons.index("a")]
            d = s
        elif "ffn_down_" in t.name:
            d = d[..., :FF]
        elif "ffn_gate_up_exps" in t.name:
            d = d[:, : 2 * FF, :]
        elif "ffn_gate_shexp" in t.name or "ffn_up_shexp" in t.name:
            d = d[:FF]
        elif "indexer.q_proj" in t.name:
            d = d[:128]
        # Peu de valeurs différentes : le fichier se compresse bien dans git.
        if d.size > 1024:
            pas = float(np.abs(d).max()) / 4
            d = np.round(d / pas) * pas if pas else d
        w.add_tensor(t.name, np.ascontiguousarray(d, dtype=np.float32))
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
