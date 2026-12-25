# llama-cpp-2 0.1.161, modifié pour Embryon

Copie de la crate [llama-cpp-2](https://crates.io/crates/llama-cpp-2) 0.1.161 (MIT OU Apache-2.0,
utilisateurs de la crate : llama-cpp-rs), avec deux ajouts qui exposent des fonctions déjà
présentes dans llama.cpp :

- `LlamaContext::set_control_vector` (`src/context.rs`) : `llama_set_adapter_cvec`, le vecteur de
  contrôle officiel de llama.cpp ;
- `LlamaContextParams::with_cb_eval` (`src/context/params/get_set.rs`) : le rappel d'évaluation
  `cb_eval`, celui qu'utilise l'outil `cvector-generator` de llama.cpp pour lire les activations.

Rien d'autre n'a changé. À retirer dès que la crate officielle propose ces deux fonctions.
