// Les bibliothèques de sherpa-onnx (libonnxruntime.so…) sont copiées à côté de
// l'exécutable : sous Linux on lui dit de les chercher là ($ORIGIN, et le
// dossier parent pour les exécutables de test rangés dans deps/). Sous
// Windows, les DLL à côté de l'exécutable sont trouvées d'office.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:$ORIGIN/..");
    }
}
