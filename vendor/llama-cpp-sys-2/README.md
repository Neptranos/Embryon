# llama-cpp-sys-2 (copie d'Embryon)

Liaison Rust de [llama-cpp-rs](https://github.com/utilityai/llama-cpp-rs) (MIT ou Apache 2.0),
commit `6edb00fcd64aae49e81687e9f1b3e8634a403e38`, avec un llama.cpp plus récent : le sous-module
`llama.cpp` pointe sur la version officielle **b13714**, celle mesurée avec Qwen4 sur la RX 6900 XT.
La version publiée sur crates.io (0.1.161) ne sait pas charger Qwen4.

Différences avec l'original :

- `src/*.rs` régénérés par son outil `generate-bindings` sur les en-têtes de b13714 ;
- `build.rs` récupère le sous-module s'il manque, et lie aussi `vendor-wuffs` (images) ;
- sous Windows, `build.rs` donne à llama.cpp le Shaderc déjà compilé du kit Vulkan (sinon il le
  recompile, ce qui exige Python) ;
- `Cargo.toml` sans la liste des fichiers à publier.

`../llama-cpp-2` (la partie sûre) est une copie sans changement. Quand crates.io publiera une
version avec llama.cpp ≥ b13714, supprimer les deux dossiers et reprendre cette version.

Changer de version : `git -C llama.cpp fetch --depth 1 origin tag bXXXXX && git -C llama.cpp checkout bXXXXX`,
puis `cargo run --bin generate-bindings` dans llama-cpp-rs avec ce même llama.cpp et recopier `src/`.
Les structures passées au moteur changent d'une version à l'autre : ne jamais sauter cette étape.
