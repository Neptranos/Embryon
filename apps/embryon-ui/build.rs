fn main() {
    // Bibliothèques de sherpa-onnx (voix) cherchées à côté de l'exécutable sous Linux
    // (comme embryon-voix) ; sous Windows, les DLL à côté de l'exécutable sont trouvées d'office.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:$ORIGIN/..");
    }
    tauri_build::build()
}
