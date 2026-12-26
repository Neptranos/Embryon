# llama-cpp-2 (copie)

Copie sans changement de `llama-cpp-2/src` de [llama-cpp-rs](https://github.com/utilityai/llama-cpp-rs),
commit `6edb00fcd64aae49e81687e9f1b3e8634a403e38` (licence MIT ou Apache 2.0) ; seul `Cargo.toml` est
adapté. Cette version n'est pas sur crates.io, et la prendre par git échoue sous Windows : cargo y
télécharge aussi le sous-module llama.cpp, dont certains chemins sont trop longs.

À remplacer par la version de crates.io quand elle suivra un llama.cpp assez récent pour Qwen4 (voir
`../llama-cpp-sys-2/README.md`).
