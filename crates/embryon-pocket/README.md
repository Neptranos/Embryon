# embryon-pocket

La voix d'Embryon : [Pocket TTS](https://github.com/kyutai-labs/pocket-tts) de Kyutai, modèle français,
voix « Estelle », calculée sur le processeur en Rust (sans Python, sans carte graphique).

- Code : copie des modules de la version Rust officielle de pocket-tts (`rust/src`, commit `796abfa`,
  licence MIT, voir `LICENSE-pocket-tts`), sur le moteur [xn-ptts](https://github.com/gradium-ai/xn-ptts).
  Retirés pour Embryon : téléchargements (Embryon les fait à l'installation), SentencePiece, serveur, CLI.
- Modèle : `kyutai/pocket-tts-without-voice-cloning`, langue `french`, par Kyutai, licence
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- Voix : `estelle` (enregistrement de Kyutai, `unmute-prod-website/developpeuse-3.wav`), CC0.
