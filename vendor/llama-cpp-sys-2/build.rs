use std::env;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr as _;

use cmake::Config;
use glob::glob;

enum WindowsVariant {
    Msvc,
    Other,
}

enum AppleVariant {
    WatchOS,
    Other,
}

enum BSDVariant {
    FreeBSD,
    OpenBSD,
    NetBSD,
    DragonFlyBSD,
}

enum TargetOs {
    Windows(WindowsVariant),
    Apple(AppleVariant),
    Linux,
    Bsd(BSDVariant),
    Android,
    Emscripten,
}

macro_rules! debug_log {
    ($($arg:tt)*) => {
        if std::env::var("BUILD_DEBUG").is_ok() {
            println!("cargo:warning=[DEBUG] {}", format!($($arg)*));
        }
    };
}

fn emit_compiler_static_archive_search_path(archive: &str) {
    let compiler = cc::Build::new().get_compiler();
    let Ok(output) = Command::new(compiler.path())
        .arg(format!("--print-file-name={archive}"))
        .output()
    else {
        return;
    };

    if !output.status.success() {
        return;
    }

    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let path = Path::new(&path);
    if path.is_file() {
        if let Some(parent) = path.parent() {
            println!("cargo:rustc-link-search=native={}", parent.display());
        }
    }
}

fn parse_target_os() -> Result<(TargetOs, String), String> {
    let target = env::var("TARGET").unwrap();

    if target.contains("windows") {
        if target.ends_with("-windows-msvc") {
            Ok((TargetOs::Windows(WindowsVariant::Msvc), target))
        } else {
            Ok((TargetOs::Windows(WindowsVariant::Other), target))
        }
    } else if target.contains("apple") {
        if target.contains("watchos") {
            Ok((TargetOs::Apple(AppleVariant::WatchOS), target))
        } else {
            Ok((TargetOs::Apple(AppleVariant::Other), target))
        }
    } else if target.contains("android")
        || target == "aarch64-linux-android"
        || target == "armv7-linux-androideabi"
        || target == "i686-linux-android"
        || target == "x86_64-linux-android"
    {
        // Handle both full android targets and short names like arm64-v8a that cargo ndk might use
        Ok((TargetOs::Android, target))
    } else if target.contains("linux") {
        Ok((TargetOs::Linux, target))
    } else if target.contains("freebsd") {
        Ok((TargetOs::Bsd(BSDVariant::FreeBSD), target))
    } else if target.contains("openbsd") {
        Ok((TargetOs::Bsd(BSDVariant::OpenBSD), target))
    } else if target.contains("netbsd") {
        Ok((TargetOs::Bsd(BSDVariant::NetBSD), target))
    } else if target.contains("dragonfly") {
        Ok((TargetOs::Bsd(BSDVariant::DragonFlyBSD), target))
    } else if target.contains("emscripten") {
        Ok((TargetOs::Emscripten, target))
    } else {
        Err(target)
    }
}

/// Filename prefix used for libraries on this platform.
///
/// This is similar to [`std::env::consts::DLL_PREFIX`].
fn lib_prefix(target_os: &TargetOs, _shared: bool) -> &'static str {
    match target_os {
        // TODO: WASM on non-emscripten also don't have this.
        TargetOs::Windows(WindowsVariant::Msvc) => "",
        _ => "lib",
    }
}

/// Filename suffix used for libraries on this platform.
///
/// This is similar to [`std::env::consts::DLL_SUFFIX`].
fn lib_suffix(target_os: &TargetOs, shared: bool) -> &'static str {
    match target_os {
        // MSVC emits .lib; the GNU (MinGW) toolchain emits .a static archives.
        TargetOs::Windows(WindowsVariant::Msvc) => ".lib",
        TargetOs::Windows(_) => ".a",
        TargetOs::Apple(_) => {
            if shared {
                ".dylib"
            } else {
                ".a"
            }
        }
        TargetOs::Linux | TargetOs::Bsd(_) | TargetOs::Android | TargetOs::Emscripten => {
            if shared {
                ".so"
            } else {
                ".a"
            }
        }
    }
}

fn extract_lib_names(dir_pattern: &Path, target_os: &TargetOs, shared: bool) -> Vec<PathBuf> {
    let pattern = dir_pattern.join(format!(
        "{}*{}",
        lib_prefix(target_os, shared),
        lib_suffix(target_os, shared)
    ));
    debug_log!("Extract libs {}", pattern.display());

    let mut libs = Vec::new();

    // Process the libraries based on the pattern
    for entry in glob(pattern.to_str().unwrap()).unwrap() {
        match entry {
            Ok(path) => libs.push(path),
            Err(e) => println!("cargo:warning=error={}", e),
        }
    }

    libs
}

/// Remove the extension and "lib" prefix (if present) from the path's file name.
fn lib_name(path: &Path) -> &str {
    let stem = path.file_stem().unwrap();
    let stem_str = stem.to_str().unwrap();
    stem_str.strip_prefix("lib").unwrap_or(stem_str)
}

fn library_file_exists(
    search_dirs: &[PathBuf],
    lib_name: &str,
    shared: bool,
    target_os: &TargetOs,
) -> bool {
    search_dirs.iter().any(|dir| {
        dir.join(format!(
            "{}{lib_name}{}",
            lib_prefix(target_os, shared),
            lib_suffix(target_os, shared)
        ))
        .is_file()
    })
}

fn validate_android_ndk(ndk_path: &str) -> Result<(), String> {
    let ndk_path = Path::new(ndk_path);

    if !ndk_path.exists() {
        return Err(format!(
            "Android NDK path does not exist: {}",
            ndk_path.display()
        ));
    }

    let toolchain_file = ndk_path.join("build/cmake/android.toolchain.cmake");
    if !toolchain_file.exists() {
        return Err(format!(
            "Android NDK toolchain file not found: {}\n\
             This indicates an incomplete NDK installation.",
            toolchain_file.display()
        ));
    }

    Ok(())
}

/// Android NDK toolchain facts derived from the environment for a given Rust
/// target triple.
///
/// Shared with the Vulkan backend build (CMake cache vars) so that it agrees
/// on which NDK, sysroot, arch and API level to use.
struct AndroidToolchain {
    /// NDK root (e.g. the value of `ANDROID_NDK`).
    ndk: String,
    /// `<toolchain_path>/sysroot`
    sysroot: String,
    /// NDK sysroot arch directory / triple, e.g. `aarch64-linux-android`.
    arch_triple: &'static str,
    /// CMake `ANDROID_ABI` name, e.g. `arm64-v8a`.
    abi: &'static str,
    /// Android API level (numeric), e.g. `28`.
    api: String,
}

fn android_toolchain(target_triple: &str) -> AndroidToolchain {
    // NDK path: explicit env vars first, then auto-detect the newest NDK under the SDK.
    let ndk = env::var("ANDROID_NDK")
        .or_else(|_| env::var("ANDROID_NDK_ROOT"))
        .or_else(|_| env::var("NDK_ROOT"))
        .or_else(|_| env::var("CARGO_NDK_ANDROID_NDK"))
        .or_else(|_| {
            if let Some(home) = env::home_dir() {
                let android_home = env::var("ANDROID_HOME")
                    .or_else(|_| env::var("ANDROID_SDK_ROOT"))
                    .unwrap_or_else(|_| format!("{}/Android/Sdk", home.display()));
                let ndk_dir = format!("{}/ndk", android_home);
                if let Ok(entries) = std::fs::read_dir(&ndk_dir) {
                    let mut versions: Vec<_> = entries
                        .filter_map(|e| e.ok())
                        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                        .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
                        .collect();
                    versions.sort();
                    if let Some(latest) = versions.last() {
                        return Ok(format!("{}/{}", ndk_dir, latest));
                    }
                }
            }
            Err(env::VarError::NotPresent)
        })
        .unwrap_or_else(|_| {
            panic!(
                "Android NDK not found. Please set one of: ANDROID_NDK, NDK_ROOT, ANDROID_NDK_ROOT\n\
                 Current target: {target_triple}\n\
                 Download from: https://developer.android.com/ndk/downloads"
            )
        });

    if let Err(e) = validate_android_ndk(&ndk) {
        panic!("{e}");
    }

    // API level: ANDROID_API_LEVEL, else the numeric part of ANDROID_PLATFORM (`android-NN`).
    let api = env::var("ANDROID_API_LEVEL")
        .or_else(|_| env::var("ANDROID_PLATFORM").map(|p| p.replace("android-", "")))
        .or_else(|_| env::var("CARGO_NDK_ANDROID_PLATFORM").map(|p| p.replace("android-", "")))
        .unwrap_or_else(|_| "28".to_string());

    let host_tag = if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else if cfg!(target_os = "linux") {
        "linux-x86_64"
    } else if cfg!(target_os = "windows") {
        "windows-x86_64"
    } else {
        panic!("Unsupported host platform for Android NDK");
    };

    // Both the sysroot arch triple (used for header/lib paths) and the CMake ABI name.
    let (arch_triple, abi) = if target_triple.contains("aarch64") {
        ("aarch64-linux-android", "arm64-v8a")
    } else if target_triple.contains("armv7") {
        ("arm-linux-androideabi", "armeabi-v7a")
    } else if target_triple.contains("x86_64") {
        ("x86_64-linux-android", "x86_64")
    } else if target_triple.contains("i686") {
        ("i686-linux-android", "x86")
    } else {
        panic!(
            "Unsupported Android target: {target_triple}\n\
             Supported: aarch64-linux-android, armv7-linux-androideabi, \
             i686-linux-android, x86_64-linux-android"
        );
    };

    let toolchain_path = format!("{ndk}/toolchains/llvm/prebuilt/{host_tag}");
    if !Path::new(&toolchain_path).exists() {
        panic!(
            "Android NDK toolchain not found at: {toolchain_path}\n\
             Please ensure you have the correct Android NDK for your platform."
        );
    }
    let sysroot = format!("{toolchain_path}/sysroot");

    // Any NDK / platform env change should re-trigger the build (all Android steps depend
    // on these), so emit the directives here rather than in one specific call site.
    for var in [
        "ANDROID_NDK",
        "ANDROID_NDK_ROOT",
        "NDK_ROOT",
        "CARGO_NDK_ANDROID_NDK",
        "ANDROID_PLATFORM",
        "ANDROID_API_LEVEL",
        "CARGO_NDK_ANDROID_PLATFORM",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    AndroidToolchain {
        ndk,
        sysroot,
        arch_triple,
        abi,
        api,
    }
}

/// Find the CMake toolchain file in `$EMSDK/upstream/emscripten/cmake`, and
/// if that fails, try to detect it by locating `emcc` in `PATH`.
///
/// FIXME(madsmtm): Upstream this into `cmake-rs`.
fn detect_emscripten_cmake_toolchain() -> String {
    let toolchain_rel = PathBuf::new()
        .join("cmake")
        .join("Modules")
        .join("Platform")
        .join("Emscripten.cmake");

    // Primary: EMSDK env var
    println!("cargo:rerun-if-env-changed=EMSDK");
    if let Ok(emsdk) = env::var("EMSDK") {
        let candidate = PathBuf::from(&emsdk)
            .join("upstream")
            .join("emscripten")
            .join(&toolchain_rel);
        if candidate.exists() {
            debug_log!("detected Emscripten CMake toolchain from EMSDK: {candidate:?}");
            return candidate.to_string_lossy().into_owned();
        }
    }

    // Fallback: find in Emscripten root
    match Command::new("em-config").arg("EMSCRIPTEN_ROOT").output() {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            debug_log!("`em-config EMSCRIPTEN_ROOT` stdout: {stdout}");
            if !stderr.is_empty() {
                for line in stderr.lines() {
                    println!("cargo:warning=`em-config EMSCRIPTEN_ROOT` stderr: {line}");
                }
            }
            if !output.status.success() {
                panic!("`em-config EMSCRIPTEN_ROOT` failed: {stderr}")
            }

            let path = Path::new(stdout.trim()).join(&toolchain_rel);
            if path.exists() {
                debug_log!("detected Emscripten CMake toolchain: {path:?}");
                return path.to_string_lossy().into_owned();
            } else {
                panic!("`em-config EMSCRIPTEN_ROOT` did not contain a CMake file at {path:?}")
            }
        }
        Err(e) => debug_log!("failed to run `em-config EMSCRIPTEN_ROOT`: {e}"),
    }

    panic!(
        "could not detect Emscripten CMake toolchain file (Emscripten.cmake), ensure `em-config` is on `PATH` or set the `EMSDK` environment variable"
    )
}

/// Embryon : réglage de l'attention pour les grandes têtes de Gemma 4 sur RDNA2, que llama.cpp ne
/// règle que jusqu'à 128 (docs/HISTORIQUE.md, « Attention des couches globales »). Écrit dans les
/// sources du sous-module, entre deux marques : le refaire ne change rien, le modifier ici suffit.
fn regler_attention_rdna2(llama_src: &Path) {
    const DEBUT: &str = "    // Embryon : debut du reglage RDNA2\n";
    const FIN: &str = "    // Embryon : fin du reglage RDNA2\n";
    const REPERE: &str =
        "    // On AMD RDNA, for small head sizes and big batch size the shader uses";
    // F16 aussi : à partir de 64 tokens lus d'un coup, llama.cpp copie le cache q8_0 en F16
    // avant l'attention, et c'est ce type qui arrive ici.
    // Tête, lignes, colonnes, row_split, d_split, sous-groupe, groupe : mesurés sur RX 6900 XT.
    const REGLAGES: &[[u32; 7]] = &[[512, 4, 32, 4, 16, 32, 128], [256, 8, 32, 4, 16, 64, 256]];

    let mut bloc = DEBUT.to_owned();
    for [tete, lignes, colonnes, rangs, largeur, sous_groupe, groupe] in REGLAGES {
        bloc.push_str(&format!(
            "    if (device->vendor_id == VK_VENDOR_ID_AMD && device->architecture == AMD_RDNA2 &&\n\
             \x20       device->subgroup_size_control && device->subgroup_min_size <= {sous_groupe} && device->subgroup_max_size >= {sous_groupe} &&\n\
             \x20       n_rows >= 16 && hsk == {tete} && hsv == {tete} && k_type == v_type &&\n\
             \x20       (k_type == GGML_TYPE_Q8_0 || k_type == GGML_TYPE_F16)) {{\n\
             \x20       vk_fa_tuning_params t = result;\n\
             \x20       t.block_rows = {lignes};\n\
             \x20       t.block_cols = {colonnes};\n\
             \x20       t.row_split = {rangs};\n\
             \x20       t.d_split = {largeur};\n\
             \x20       t.subgroup_size = {sous_groupe};\n\
             \x20       t.workgroup_size = {groupe};\n\
             \x20       if (ggml_vk_flash_attn_scalar_shmem_support(device, t, hsk, hsv, f32acc, k_type, v_type)) {{\n\
             \x20           result = t;\n\
             \x20       }}\n\
             \x20   }}\n"
        ));
    }
    bloc.push_str(FIN);

    let fichier = llama_src.join("ggml/src/ggml-vulkan/ggml-vulkan.cpp");
    let source = std::fs::read_to_string(&fichier).expect("ggml-vulkan.cpp illisible");
    let mut neuf = source.clone();
    if let (Some(d), Some(f)) = (neuf.find(DEBUT), neuf.find(FIN)) {
        neuf.replace_range(d..f + FIN.len(), "");
    }
    // Une nouvelle version de llama.cpp a pu bouger : le savoir, plutôt que perdre le réglage.
    assert_eq!(
        neuf.matches(REPERE).count(),
        1,
        "llama.cpp a changé : revoir regler_attention_rdna2 (vendor/llama-cpp-sys-2/build.rs)"
    );
    neuf = neuf.replace(REPERE, &format!("{bloc}{REPERE}"));
    // Au-delà de 19 200 tokens de contexte, llama.cpp groupe le token écrit et la devinette : cela
    // demande 8 lignes par bloc, lentes ici pour une tête de 512 (écriture de 61 à 46 tokens/s).
    const GROUPER: &str = "    if (!disable_qtok_fold && gqa_ratio > 1";
    const SAUF_RDNA2: &str = "    if (!(ctx->device->architecture == AMD_RDNA2 && HSK >= 512) && !disable_qtok_fold && gqa_ratio > 1";
    if !neuf.contains(SAUF_RDNA2) {
        assert_eq!(
            neuf.matches(GROUPER).count(),
            1,
            "llama.cpp a changé : revoir le groupement des tokens (vendor/llama-cpp-sys-2/build.rs)"
        );
        neuf = neuf.replace(GROUPER, SAUF_RDNA2);
    }
    if neuf != source {
        std::fs::write(&fichier, neuf).expect("réglage de l'attention non écrit");
    }
}

/// Embryon : à la lecture, un expert remplit rarement sa tuile de calcul, et llama.cpp calculait
/// aussi les colonnes vides. Mesuré sur RX 6900 XT : 10 % de temps et 7 à 9 % d'énergie en moins,
/// mêmes réponses (docs/HISTORIQUE.md). Chaque ajout est fait avant sa ligne repère.
fn sauter_experts_vides(llama_src: &Path) {
    const SAUTER: &str = "#ifdef MUL_MAT_ID\n        // Embryon : colonnes vides\n        if (warp_c * WN + tiwc * TN < _ne1)\n#endif\n";
    const AJOUTS: [(&str, &str, &str); 3] = [
        (
            "mul_mm.comp",
            "        [[unroll]] for (uint i = 0; i < BK / BK_STEP; i++) {",
            SAUTER,
        ),
        (
            "mul_mmq.comp",
            "            const u16vec2 row_idx = row_ids[buf_ib];",
            "            if (buf_ib >= _ne1) break; // Embryon : colonne vide\n",
        ),
        (
            "mul_mmq.comp",
            "        for (uint k_step = 0; k_step < BK_STEP; k_step++) {",
            SAUTER,
        ),
    ];
    for (nom, repere, ajout) in AJOUTS {
        let fichier = llama_src
            .join("ggml/src/ggml-vulkan/vulkan-shaders")
            .join(nom);
        let source =
            std::fs::read_to_string(&fichier).unwrap_or_else(|e| panic!("{nom} illisible : {e}"));
        let voulu = format!("{ajout}{repere}");
        if source.contains(&voulu) {
            continue;
        }
        // Les shaders ne se compilent qu'au lancement : une variable disparue se verrait trop tard.
        for mot in ["warp_c * WN", "tiwc * TN", "if (row_i >= _ne1) break;"] {
            assert!(
                source.contains(mot),
                "llama.cpp a changé ({nom}, « {mot} ») : revoir sauter_experts_vides (vendor/llama-cpp-sys-2/build.rs)"
            );
        }
        assert_eq!(
            source.matches(repere).count(),
            1,
            "llama.cpp a changé ({nom}) : revoir sauter_experts_vides (vendor/llama-cpp-sys-2/build.rs)"
        );
        std::fs::write(&fichier, source.replace(repere, &voulu))
            .unwrap_or_else(|e| panic!("{nom} non écrit : {e}"));
    }
}

/// Embryon : la conversation mise de côté passe par un tampon aussi grand qu'elle, gardé ensuite
/// (407 Mo à 10 000 tokens). La copie sait déjà se faire en plusieurs fois : 32 Mo suffisent.
fn copie_par_morceaux(llama_src: &Path) {
    const AVANT: &str = "std::min(total, (size_t) device->suballocation_block_size)";
    const APRES: &str = "std::min(total, std::min((size_t) device->suballocation_block_size, (size_t) 32 * 1024 * 1024))";
    let fichier = llama_src.join("ggml/src/ggml-vulkan/ggml-vulkan-buffers.cpp");
    let source = std::fs::read_to_string(&fichier).expect("ggml-vulkan-buffers.cpp illisible");
    if source.contains(APRES) {
        return;
    }
    assert_eq!(
        source.matches(AVANT).count(),
        1,
        "llama.cpp a changé : revoir copie_par_morceaux (vendor/llama-cpp-sys-2/build.rs)"
    );
    std::fs::write(&fichier, source.replace(AVANT, APRES)).expect("copie par morceaux non écrite");
}

/// Embryon : un contexte avec un rappel d'évaluation attend la carte après chaque morceau de
/// calcul, même quand le rappel ne demande rien, et cela ralentit tout. Cet interrupteur le laisse
/// installé sans rien coûter : il ne sert que pour une lecture dosée (docs/HISTORIQUE.md).
fn calcul_par_etapes(llama_src: &Path) {
    const AVANT: &str = "        if (!sched->callback_eval) {\n";
    const APRES: &str = "        if (!sched->callback_eval || !ggml_embryon_par_etapes) {\n";
    const FONCTION: &str =
        "static enum ggml_status ggml_backend_sched_compute_splits(ggml_backend_sched_t sched) {";
    let fichier = llama_src.join("ggml/src/ggml-backend.cpp");
    let source = std::fs::read_to_string(&fichier)
        .expect("ggml-backend.cpp illisible")
        .replace("\r\n", "\n");
    if source.contains(APRES) {
        return;
    }
    assert!(
        source.matches(AVANT).count() == 1 && source.matches(FONCTION).count() == 1,
        "llama.cpp a changé : revoir calcul_par_etapes (vendor/llama-cpp-sys-2/build.rs)"
    );
    let neuf = source.replace(AVANT, APRES).replace(
        FONCTION,
        &format!("extern \"C\" {{ volatile int ggml_embryon_par_etapes = 0; }}\n\n{FONCTION}"),
    );
    std::fs::write(&fichier, neuf).expect("calcul par étapes non écrit");
}

/// Embryon : une place refusée par la carte pendant un calcul lève une exception C++ qui, à travers
/// Rust, ferme le programme. Le calcul échoue à la place, et ce contexte ne calcule plus : ce qu'il
/// contient n'est plus sûr (crates/embryon-llm/src/panne.rs).
fn rattraper_pannes(llama_src: &Path) {
    const MARQUE: &str = "llama_embryon_panne";
    const CONSTRUCTEUR: &str = "\nllama_context::llama_context(\n";
    const LIBERER: &str = "void llama_free(llama_context * ctx) {\n    delete ctx;\n}\n";
    const ATTENDRE: &str = "    ggml_backend_sched_synchronize(sched.get());\n\n    // FIXME: if multiple single tokens";
    const CALCULER: &str =
        "    const int ret = ctx->decode(batch);\n    if (ret != 0 && ret != 1) {";
    let fichier = llama_src.join("src/llama-context.cpp");
    let source = std::fs::read_to_string(&fichier)
        .expect("llama-context.cpp illisible")
        .replace("\r\n", "\n");
    if source.contains(MARQUE) {
        return;
    }
    for repere in [CONSTRUCTEUR, LIBERER, ATTENDRE, CALCULER] {
        assert_eq!(
            source.matches(repere).count(),
            1,
            "llama.cpp a changé : revoir rattraper_pannes (vendor/llama-cpp-sys-2/build.rs)"
        );
    }
    let definitions = r#"
extern "C" {
    volatile int llama_embryon_panne = 0;
    volatile int llama_embryon_panne_essai = 0;
}
static const llama_context * volatile embryon_ctx_en_panne = nullptr;

static void embryon_noter_panne(const llama_context * ctx, const char * quoi) {
    LLAMA_LOG_ERROR("embryon: calcul abandonne : %s\n", quoi);
    embryon_ctx_en_panne = ctx;
    llama_embryon_panne = 1;
}
"#;
    let neuf = source
        .replace(CONSTRUCTEUR, &format!("{definitions}{CONSTRUCTEUR}"))
        .replace(
            LIBERER,
            "void llama_free(llama_context * ctx) {\n    delete ctx;\n    \
             if (embryon_ctx_en_panne == ctx) {\n        embryon_ctx_en_panne = nullptr;\n    }\n}\n",
        )
        .replace(
            ATTENDRE,
            "    try {\n        ggml_backend_sched_synchronize(sched.get());\n    \
             } catch (const std::exception & e) {\n        embryon_noter_panne(this, e.what());\n    }\n\n    \
             // FIXME: if multiple single tokens",
        )
        .replace(
            CALCULER,
            r#"    int ret = -4;
    if (embryon_ctx_en_panne != ctx) {
        try {
            if (llama_embryon_panne_essai > 0) {
                llama_embryon_panne_essai = llama_embryon_panne_essai - 1;
                if (llama_embryon_panne_essai == 0) {
                    throw std::runtime_error("essai de panne");
                }
            }
            ret = ctx->decode(batch);
        } catch (const std::exception & e) {
            embryon_noter_panne(ctx, e.what());
        }
    }
    if (ret != 0 && ret != 1) {"#,
        );
    std::fs::write(&fichier, neuf).expect("rattrapage des pannes non écrit");
}

/// Embryon : télécharge llama.cpp (sous-module, version figée par le dépôt) s'il manque,
/// pour qu'un simple « git clone » puis « cargo build » suffise.
fn recuperer_llama_cpp(crate_dir: &Path, llama_src: &Path) {
    if llama_src.join("CMakeLists.txt").is_file() {
        return;
    }
    let ok = Command::new("git")
        .current_dir(crate_dir)
        // Sous Windows, certains chemins de llama.cpp dépassent la limite habituelle.
        .args(["-c", "core.longpaths=true"])
        .args([
            "submodule",
            "update",
            "--init",
            "--depth",
            "1",
            "--",
            "llama.cpp",
        ])
        .status()
        .is_ok_and(|s| s.success());
    if !ok || !llama_src.join("CMakeLists.txt").is_file() {
        panic!(
            "sources de llama.cpp absentes : lance « git submodule update --init --depth 1 » \
             à la racine du dépôt (connexion Internet nécessaire)"
        );
    }
}

/// Embryon : llama.cpp recompile Shaderc depuis ses sources, ce qui exige Python. Le kit Vulkan
/// pour Windows livre déjà Shaderc compilé : on le présente à llama.cpp sous la forme attendue
/// par son option `GGML_VULKAN_SHADERC_SOURCE_DIR`. Python n'est alors plus nécessaire.
fn shaderc_du_kit(kit: &Path, out_dir: &Path) -> Result<PathBuf, String> {
    let lib = kit.join("Lib").join("shaderc_combined.lib");
    if !lib.is_file() {
        return Err(format!("{} est absent", lib.display()));
    }
    let include = kit.join("Include");
    let lire = |f: &Path| std::fs::read_to_string(f).map_err(|e| format!("{} : {e}", f.display()));
    let infos = lire(&include.join("glslang").join("build_info.h"))?;
    let nombre = |nom: &str| {
        infos
            .lines()
            .find_map(|l| {
                let mut mots = l.split_whitespace();
                (mots.next() == Some("#define") && mots.next() == Some(nom))
                    .then(|| mots.next()?.parse::<u32>().ok())
                    .flatten()
            })
            .ok_or_else(|| format!("{nom} introuvable dans glslang/build_info.h"))
    };
    // llama.cpp vérifie lui-même que cette version lui suffit.
    let version = format!(
        "{}.{}.{}",
        nombre("GLSLANG_VERSION_MAJOR")?,
        nombre("GLSLANG_VERSION_MINOR")?,
        nombre("GLSLANG_VERSION_PATCH")?
    );

    let racine = out_dir.join("shaderc-kit");
    let ecrire = |relatif: &str, contenu: &[u8]| -> Result<(), String> {
        let f = racine.join(relatif);
        std::fs::create_dir_all(f.parent().unwrap())
            .and_then(|()| std::fs::write(&f, contenu))
            .map_err(|e| format!("{} : {e}", f.display()))
    };
    let copier = |source: &Path, relatif: &str| -> Result<(), String> {
        let contenu = std::fs::read(source).map_err(|e| format!("{} : {e}", source.display()))?;
        ecrire(relatif, &contenu)
    };
    let entetes = include.join("shaderc");
    for f in std::fs::read_dir(&entetes).map_err(|e| format!("{} : {e}", entetes.display()))? {
        let f = f.map_err(|e| e.to_string())?;
        let nom = f.file_name().to_string_lossy().into_owned();
        copier(&f.path(), &format!("libshaderc/include/shaderc/{nom}"))?;
    }
    copier(
        &include.join("spirv-tools").join("libspirv.h"),
        "third_party/spirv-tools/include/spirv-tools/libspirv.h",
    )?;
    copier(
        &include.join("spirv").join("unified1").join("spirv.hpp"),
        "third_party/spirv-headers/include/spirv/unified1/spirv.hpp",
    )?;
    for dep in ["spirv-tools", "spirv-headers"] {
        ecrire(&format!("third_party/{dep}/CMakeLists.txt"), b"")?;
    }
    ecrire(
        "third_party/glslang/CMakeLists.txt",
        format!("set(GLSLANG_VERSION {version})\n").as_bytes(),
    )?;
    let lib = lib.display().to_string().replace('\\', "/");
    ecrire(
        "CMakeLists.txt",
        format!(
            r#"add_subdirectory(third_party/glslang)
set(sortie "${{CMAKE_BINARY_DIR}}/lib/$<CONFIG>")
add_custom_target(shaderc_combined
    COMMAND "${{CMAKE_COMMAND}}" -E make_directory "${{sortie}}"
    COMMAND "${{CMAKE_COMMAND}}" -E copy_if_different
        "{lib}" "${{sortie}}/${{GGML_VK_SHADERC_ARCHIVE_PREFIX}}shaderc_combined${{CMAKE_STATIC_LIBRARY_SUFFIX}}"
    VERBATIM)
"#
        )
        .as_bytes(),
    )?;

    // Une configuration faite avant ce réglage ne le verrait pas : on la refait.
    let build = out_dir.join("build");
    if std::fs::read_to_string(build.join("CMakeCache.txt"))
        .is_ok_and(|cache| !cache.contains("shaderc-kit"))
    {
        std::fs::remove_dir_all(&build).map_err(|e| format!("{} : {e}", build.display()))?;
    }
    Ok(racine)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();

    let (target_os, target_triple) =
        parse_target_os().unwrap_or_else(|t| panic!("Failed to parse target os {t}"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("Failed to get CARGO_MANIFEST_DIR");
    let llama_src = Path::new(&manifest_dir).join("llama.cpp");
    // Embryon : sources absentes (dépôt cloné sans sous-modules) → on les récupère.
    recuperer_llama_cpp(Path::new(&manifest_dir), &llama_src);
    copie_par_morceaux(&llama_src);
    regler_attention_rdna2(&llama_src);
    sauter_experts_vides(&llama_src);
    calcul_par_etapes(&llama_src);
    rattraper_pannes(&llama_src);
    let build_shared_libs = cfg!(feature = "dynamic-link");

    let build_shared_libs = std::env::var("LLAMA_BUILD_SHARED_LIBS")
        .map(|v| v == "1")
        .unwrap_or(build_shared_libs);

    // Default to compiling llama.cpp in release mode (though with debug info
    // if requested).
    //
    // This can be overwritten with `CMAKE_BUILD_TYPE` or `LLAMA_LIB_PROFILE`.
    let profile = if std::env::var("DEBUG").unwrap() == "true" {
        "RelWithDebInfo".to_string()
    } else {
        "Release".to_string()
    };
    let profile = env::var("LLAMA_LIB_PROFILE").unwrap_or(profile);

    let static_crt = env::var("LLAMA_STATIC_CRT")
        .map(|v| v == "1")
        .unwrap_or(false);

    println!("cargo:rerun-if-env-changed=LLAMA_LIB_PROFILE");
    println!("cargo:rerun-if-env-changed=LLAMA_BUILD_SHARED_LIBS");
    println!("cargo:rerun-if-env-changed=LLAMA_STATIC_CRT");

    debug_log!("TARGET: {}", target_triple);
    debug_log!("CARGO_MANIFEST_DIR: {}", manifest_dir);
    debug_log!("OUT_DIR: {}", out_dir.display());
    debug_log!("BUILD_SHARED: {}", build_shared_libs);

    // Make sure that changes to the llama.cpp project trigger a rebuild.
    //
    // Keep this in sync with the `package.include` key in `Cargo.toml`.
    rebuild_if_changed(llama_src.join("ggml"));
    rebuild_if_changed(llama_src.join("include"));
    rebuild_if_changed(llama_src.join("common"));
    rebuild_if_changed(llama_src.join("src"));
    rebuild_if_changed(llama_src.join("tools").join("mtmd"));
    rebuild_if_changed(llama_src.join("vendor"));
    rebuild_if_changed(llama_src.join("convert_hf_to_gguf.py"));
    rebuild_if_changed(llama_src.join("pocs"));
    rebuild_if_changed(llama_src.join("CMakeLists.txt"));
    rebuild_if_changed(llama_src.join("cmake"));
    rebuild_if_changed(llama_src.join("tools").join("CMakeLists.txt"));

    // Use all available cores except 2 to
    let cmake_build_parallelism_level =
        match env::var("CMAKE_BUILD_PARALLEL_LEVEL").map(|v| NonZeroUsize::from_str(&v)) {
            Ok(Ok(v)) => v.to_string(),
            _ => std::thread::available_parallelism()
                .expect("failed to load available parallelism")
                .get()
                .to_string(),
        };
    env::set_var("CMAKE_BUILD_PARALLEL_LEVEL", cmake_build_parallelism_level);

    if cfg!(feature = "common") {
        println!("cargo:rerun-if-changed=wrapper_utils.h");
        println!("cargo:rerun-if-changed=wrapper_common.h");
        println!("cargo:rerun-if-changed=wrapper_common.cpp");
        let mut common_wrapper_build = cc::Build::new();
        common_wrapper_build
            .cpp(true)
            .file("wrapper_common.cpp")
            .include(&llama_src)
            .include(llama_src.join("common"))
            .include(llama_src.join("include"))
            .include(llama_src.join("ggml/include"))
            .include(llama_src.join("vendor"))
            .std("c++17")
            .pic(true);

        if matches!(target_os, TargetOs::Windows(WindowsVariant::Msvc)) {
            // FIXME(madsmtm): Why is this flag necessary for clang-cl?
            common_wrapper_build.flag("/EHsc");
        }

        // Suppress cc's automatic C++ stdlib link when this build script already
        // emits an explicit `cargo:rustc-link-lib` for it. Otherwise Apple
        // gets duplicate `-lc++` (cc defaults to `c++` there, and we println
        // the same flag below), which has segfaulted clang under memory pressure.
        // Android static-stdcxx still needs this so we can link `c++_static`
        // instead of cc's default `c++_shared`.
        if matches!(target_os, TargetOs::Apple(_))
            || (matches!(target_os, TargetOs::Android) && cfg!(feature = "static-stdcxx"))
        {
            common_wrapper_build.cpp_link_stdlib(None);
        }

        common_wrapper_build.compile("llama_cpp_sys_2_common_wrapper");
    }

    // Build with Cmake

    let mut config = Config::new(&llama_src);

    // Would require extra source files to pointlessly
    // be included in what's uploaded to and downloaded from
    // crates.io, so deactivating these instead
    config.define("LLAMA_BUILD_TESTS", "OFF");
    config.define("LLAMA_BUILD_EXAMPLES", "OFF");
    config.define("LLAMA_BUILD_SERVER", "OFF");
    config.define("LLAMA_BUILD_TOOLS", "OFF");
    // `app` (the unified `llama` binary) defaults to ON when llama.cpp is the
    // top-level CMake project; it pulls in server/tool internals we don't build.
    config.define("LLAMA_BUILD_APP", "OFF");
    config.define(
        "LLAMA_BUILD_COMMON",
        if cfg!(feature = "common") {
            "ON"
        } else {
            "OFF"
        },
    );
    // Disable find_package(OpenSSL), we don't need that since we're not
    // buildings server.cpp.
    config.define("LLAMA_OPENSSL", "OFF");

    if matches!(target_os, TargetOs::Windows(WindowsVariant::Msvc)) {
        config.cxxflag("/EHsc");
    }

    // Pass CMAKE_ environment variables down to CMake
    for (key, value) in env::vars() {
        if key.starts_with("CMAKE_") {
            config.define(&key, &value);
        }
    }

    // Also forward GGML_ environment variables as CMake cache entries, so a
    // downstream can toggle any ggml build option without patching this build
    // script. For example `GGML_CPU_REPACK=OFF` keeps Q4_0 weights in their
    // original (mmap-friendly) layout instead of the runtime-repacked, anon-RAM
    // one — needed when mmap-streaming a model that is larger than RAM.
    //
    // Precedence: options this build script sets explicitly further down
    // (GGML_NATIVE, GGML_AVX*, GGML_CUDA, …) are defined after this loop and so
    // win over any env value; only options left unset here are overridable.
    for (key, value) in env::vars() {
        if key.starts_with("GGML_") {
            println!("cargo:rerun-if-env-changed={key}");
            config.define(&key, &value);
        }
    }

    // extract the target-cpu config value, if specified
    let target_cpu = std::env::var("CARGO_ENCODED_RUSTFLAGS")
        .ok()
        .and_then(|rustflags| {
            rustflags
                .split('\x1f')
                .find(|f| f.contains("target-cpu="))
                .and_then(|f| f.split("target-cpu=").nth(1))
                .map(|s| s.to_string())
        });

    // Emscripten doesn't use -march or x86/ARM feature flags — emcc handles SIMD128 internally.
    if matches!(target_os, TargetOs::Emscripten) {
        config.define("GGML_NATIVE", "OFF");
    } else if target_cpu == Some("native".into()) {
        debug_log!("Detected target-cpu=native, compiling with GGML_NATIVE");
        config.define("GGML_NATIVE", "ON");
    }
    // if native isn't specified, enable specific features for ggml instead
    else {
        // rust code isn't using `target-cpu=native`, so llama.cpp shouldn't use GGML_NATIVE either
        config.define("GGML_NATIVE", "OFF");

        // if `target-cpu` is set, also set -march/-mcpu for llama.cpp to the same value
        if let Some(ref cpu) = target_cpu {
            let flag = if target_triple.starts_with("powerpc") {
                "-mcpu"
            } else {
                "-march"
            };
            debug_log!("Setting baseline architecture: {}={}", flag, cpu);
            config.cflag(format!("{}={}", flag, cpu));
            config.cxxflag(format!("{}={}", flag, cpu));
        }

        // cargo only sets this when at least one target feature is enabled, which
        // is not the case on e.g. powerpc64/powerpc64le
        let features = std::env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
        debug_log!("Compiling with target features: {}", features);

        // list of rust target_features here:
        //   https://doc.rust-lang.org/reference/attributes/codegen.html#the-target_feature-attribute
        // GGML config flags have been found by looking at:
        //   llama.cpp/ggml/src/ggml-cpu/CMakeLists.txt
        for feature in features.split(',') {
            match feature {
                "avx" => {
                    config.define("GGML_AVX", "ON");
                }
                "avx2" => {
                    config.define("GGML_AVX2", "ON");
                }
                "avx512bf16" => {
                    config.define("GGML_AVX512_BF16", "ON");
                }
                "avx512vbmi" => {
                    config.define("GGML_AVX512_VBMI", "ON");
                }
                "avx512vnni" => {
                    config.define("GGML_AVX512_VNNI", "ON");
                }
                "avxvnni" => {
                    config.define("GGML_AVX_VNNI", "ON");
                }
                "bmi2" => {
                    config.define("GGML_BMI2", "ON");
                }
                "f16c" => {
                    config.define("GGML_F16C", "ON");
                }
                "fma" => {
                    config.define("GGML_FMA", "ON");
                }
                "sse4.2" => {
                    config.define("GGML_SSE42", "ON");
                }
                _ => {
                    debug_log!(
                        "Unrecognized cpu feature: '{}' - skipping GGML config for it.",
                        feature
                    );
                    continue;
                }
            };
        }
    }

    config.define(
        "BUILD_SHARED_LIBS",
        if build_shared_libs { "ON" } else { "OFF" },
    );

    if matches!(target_os, TargetOs::Apple(_)) {
        config.define("GGML_BLAS", "OFF");
    }

    // watchOS has no Metal framework, so disable the Metal backend there.
    // Also define _DARWIN_C_SOURCE so BSD types (u_int, u_char, u_short) used by
    // some sources are visible — implicit on macOS/iOS but not on watchOS.
    if matches!(target_os, TargetOs::Apple(AppleVariant::WatchOS)) {
        config.define("GGML_METAL", "OFF");
        config.cflag("-D_DARWIN_C_SOURCE");
        config.cxxflag("-D_DARWIN_C_SOURCE");
    }

    if (matches!(target_os, TargetOs::Windows(WindowsVariant::Msvc))
        && matches!(
            profile.as_str(),
            "Release" | "RelWithDebInfo" | "MinSizeRel"
        ))
    {
        // Debug Rust builds under MSVC turn off optimization even though we're ideally building the release profile of llama.cpp.
        // Looks like an upstream bug:
        // https://github.com/rust-lang/cmake-rs/issues/240
        // For now explicitly reinject the optimization flags that a CMake Release build is expected to have on in this scenario.
        // This fixes CPU inference performance when part of a Rust debug build.
        for flag in &["/O2", "/DNDEBUG", "/Ob2"] {
            config.cflag(flag);
            config.cxxflag(flag);
        }
    }

    config.static_crt(static_crt);

    if matches!(target_os, TargetOs::Android) {
        if cfg!(feature = "shared-stdcxx") && cfg!(feature = "static-stdcxx") {
            panic!("Features 'shared-stdcxx' and 'static-stdcxx' are mutually exclusive");
        }

        let tc = android_toolchain(&target_triple);

        // CMake cross-compile toolchain file + target platform/ABI selection.
        config.define(
            "CMAKE_TOOLCHAIN_FILE",
            format!("{}/build/cmake/android.toolchain.cmake", tc.ndk),
        );
        config.define("ANDROID_PLATFORM", format!("android-{}", tc.api));
        config.define("ANDROID_ABI", tc.abi);

        // Configure C++ standard library linkage for Android.
        // By default, the NDK toolchain uses c++_shared.
        // The shared-stdcxx and static-stdcxx features allow explicit control.
        if cfg!(feature = "static-stdcxx") {
            config.define("ANDROID_STL", "c++_static");
        } else if cfg!(feature = "shared-stdcxx") {
            config.define("ANDROID_STL", "c++_shared");
        }

        // Configure architecture-specific compiler flags
        match tc.abi {
            "arm64-v8a" => {
                config.cflag("-march=armv8-a");
                config.cxxflag("-march=armv8-a");
                // Allow overriding ggml-cpu's Arm architecture, e.g. to enable the
                // int8 dot-product / matmul kernels (`armv8.2-a+dotprod`,
                // `armv8.6-a+i8mm`) on capable devices — Q4_K_M is several times
                // faster with them. Opt-in via the `GGML_CPU_ARM_ARCH` env var so the
                // default (`armv8-a`) is unchanged; this mirrors the Linux aarch64
                // path, which already sets `GGML_CPU_ARM_ARCH`.
                println!("cargo:rerun-if-env-changed=GGML_CPU_ARM_ARCH");
                if let Ok(arch) = std::env::var("GGML_CPU_ARM_ARCH") {
                    config.define("GGML_CPU_ARM_ARCH", &arch);
                }
            }
            "armeabi-v7a" => {
                config.cflag("-march=armv7-a");
                config.cxxflag("-march=armv7-a");
                config.cflag("-mfpu=neon");
                config.cxxflag("-mfpu=neon");
                config.cflag("-mthumb");
                config.cxxflag("-mthumb");
            }
            "x86_64" => {
                config.cflag("-march=x86-64");
                config.cxxflag("-march=x86-64");
            }
            "x86" => {
                config.cflag("-march=i686");
                config.cxxflag("-march=i686");
            }
            _ => {}
        }

        // Android-specific CMake configurations
        config.define("GGML_LLAMAFILE", "OFF");

        // Link Android system libraries
        println!("cargo:rustc-link-lib=log");
        println!("cargo:rustc-link-lib=android");
    }

    if let TargetOs::Emscripten = &target_os {
        assert!(!build_shared_libs, "WASM only supports static linking");

        let toolchain_file = detect_emscripten_cmake_toolchain();
        config.define("CMAKE_TOOLCHAIN_FILE", &toolchain_file);

        // Make Emscripten.cmake set `CMAKE_SYSTEM_PROCESSOR` to something
        // that llama.cpp understands, instead of the bogus x86 that it
        // defaults to for (apparent) compatibility with OpenCV.
        // https://github.com/emscripten-core/emscripten/blob/d6c521a7f05449857c76bd99e396895583cf2083/cmake/Modules/Platform/Emscripten.cmake#L30-L37
        config.define("EMSCRIPTEN_SYSTEM_PROCESSOR", &target_arch);

        // Disable OpenSSL, it's hard to link to with Emscripten.
        config.define("LLAMA_OPENSSL", "OFF");

        let mem64 = match &*target_arch {
            "wasm32" => "OFF",
            "wasm64" => "ON",
            _ => panic!("unsupported WASM arch: {target_arch}"),
        };
        config.define("LLAMA_WASM_MEM64", mem64);
    }

    if matches!(target_os, TargetOs::Linux | TargetOs::Bsd(_))
        && target_triple.contains("aarch64")
        && target_cpu != Some("native".into())
    {
        // If the target-cpu is not specified as native, we take off the native ARM64 support.
        // It is useful in docker environments where the native feature is not enabled.
        config.define("GGML_NATIVE", "OFF");

        // ...but do NOT pin a single architecture when `dynamic-backends` is on:
        // that feature sets GGML_CPU_ALL_VARIANTS, and ggml rejects the pair
        //     "Cannot use both GGML_CPU_ARM_ARCH and GGML_CPU_ALL_VARIANTS"
        // (ggml/src/CMakeLists.txt), so every non-native aarch64 Linux build with
        // the feature enabled fails at configure time. `target-cpu=native` is the
        // only value that skips this block, and it is unusable for a distributed
        // artifact because it compiles for the build machine's own CPU.
        //
        // Leaving the variable unset is what the feature wants anyway:
        // GGML_CPU_ALL_VARIANTS builds armv8.0 through armv9.2 and dispatches on
        // the host's capabilities at load time, which is strictly better than the
        // fixed armv8-a baseline this line would otherwise impose.
        if !cfg!(feature = "dynamic-backends") {
            config.define("GGML_CPU_ARM_ARCH", "armv8-a");
        }
    }

    if cfg!(feature = "vulkan") {
        config.define("GGML_VULKAN", "ON");
        match target_os {
            TargetOs::Windows(_) => {
                let vulkan_path = env::var("VULKAN_SDK").expect(
                    "Please install Vulkan SDK and ensure that VULKAN_SDK env variable is set",
                );
                let vulkan_lib_path = Path::new(&vulkan_path).join("Lib");
                println!(
                    "cargo:rustc-link-search=native={}",
                    vulkan_lib_path.display()
                );
                println!("cargo:rustc-link-lib=vulkan-1");

                // workaround for this error: "FileTracker : error FTK1011: could not create the new file tracking log file"
                // it has to do with MSBuild FileTracker not respecting the path
                // limit configuration set in the windows registry.
                // I'm not sure why that's a thing, but this makes my builds work.
                // (crates that depend on llama-cpp-rs w/ vulkan easily exceed the default PATH_MAX on windows)
                // MSVC-only: MSBuild FileTracker and /FS do not exist on the GNU (MinGW)
                // toolchain — gcc parses "/FS" as a linker input path and fails.
                if matches!(target_os, TargetOs::Windows(WindowsVariant::Msvc)) {
                    env::set_var("TrackFileAccess", "false");
                    // since we disabled TrackFileAccess, we can now run into problems with parallel
                    // access to pdb files. /FS solves this.
                    config.cflag("/FS");
                    config.cxxflag("/FS");

                    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
                    let shaderc =
                        shaderc_du_kit(Path::new(&vulkan_path), &out_dir).unwrap_or_else(|e| {
                            panic!("Shaderc du kit Vulkan ({vulkan_path}) inutilisable : {e}")
                        });
                    config.define(
                        "GGML_VULKAN_SHADERC_SOURCE_DIR",
                        shaderc.display().to_string().replace('\\', "/"),
                    );
                }
            }
            TargetOs::Linux | TargetOs::Bsd(_) => {
                // If we are not using system provided vulkan SDK, add vulkan libs for linking
                if let Ok(vulkan_path) = env::var("VULKAN_SDK") {
                    let vulkan_lib_path = Path::new(&vulkan_path).join("lib");
                    println!(
                        "cargo:rustc-link-search=native={}",
                        vulkan_lib_path.display()
                    );
                }
                println!("cargo:rustc-link-lib=vulkan");
            }
            TargetOs::Android => {
                // Cross-compiling the Vulkan backend for Android needs a few things the NDK
                // toolchain can't supply on its own, because its CMake toolchain re-roots
                // find_package() into the NDK sysroot (so FindVulkan / find_package(SPIRV-Headers)
                // can't discover host packages):
                //
                //   * Vulkan headers WITH the C++ bindings (`vulkan/vulkan.hpp`). The NDK ships
                //     only the C headers, but ggml-vulkan is C++ — so the caller points
                //     VULKAN_INCLUDE_DIR at a full Vulkan-Hpp header set (e.g. a `vulkan-headers`
                //     package). It may be newer than the device loader; the loader is compatible.
                //   * SPIRV-Headers (ggml-vulkan does `find_package(SPIRV-Headers CONFIG)` and
                //     `#include <spirv/unified1/spirv.hpp>`). SPIRV_HEADERS_DIR points at the dir
                //     holding SPIRV-HeadersConfig.cmake; the headers are added to the compile line
                //     (defaulting to alongside the Vulkan headers, e.g. /usr/include).
                //
                // The Vulkan *loader* to link against is in the NDK sysroot (per-API
                // libvulkan.so) and `glslc` is a host tool on PATH, so both are auto-detected.
                // The device provides the real driver at runtime.
                let tc = android_toolchain(&target_triple);

                // Headers with the C++ bindings — the NDK lacks vulkan.hpp.
                let vk_include = env::var("VULKAN_INCLUDE_DIR").expect(
                    "the Vulkan backend for Android requires VULKAN_INCLUDE_DIR to point at \
                     Vulkan headers that include <vulkan/vulkan.hpp> (the NDK ships only the C \
                     headers)",
                );
                config.define("Vulkan_INCLUDE_DIR", &vk_include);

                // Loader from the NDK sysroot; the device supplies the driver at runtime.
                config.define(
                    "Vulkan_LIBRARY",
                    format!(
                        "{}/usr/lib/{}/{}/libvulkan.so",
                        tc.sysroot, tc.arch_triple, tc.api
                    ),
                );

                // Host shader compiler for the vulkan-shaders-gen build tool.
                let glslc = env::var("VULKAN_GLSLC")
                    .ok()
                    .or_else(|| {
                        env::var_os("PATH").and_then(|paths| {
                            env::split_paths(&paths)
                                .map(|p| p.join("glslc"))
                                .find(|p| p.exists())
                                .map(|p| p.to_string_lossy().into_owned())
                        })
                    })
                    .expect(
                        "the Vulkan backend for Android requires `glslc` on PATH or VULKAN_GLSLC",
                    );
                config.define("Vulkan_GLSLC_EXECUTABLE", glslc);

                // SPIRV-Headers: the CONFIG package plus its include dir on the compile line
                // (the CONFIG target's interface include is not propagated under the toolchain).
                let spirv_dir = env::var("SPIRV_HEADERS_DIR").expect(
                    "the Vulkan backend for Android requires SPIRV_HEADERS_DIR to point at the \
                     directory containing SPIRV-HeadersConfig.cmake",
                );
                config.define("SPIRV-Headers_DIR", spirv_dir);
                let spirv_include = env::var("SPIRV_HEADERS_INCLUDE_DIR").unwrap_or(vk_include);
                config.cflag(format!("-I{spirv_include}"));
                config.cxxflag(format!("-I{spirv_include}"));

                // Resolved from the device's libvulkan.so at load time.
                println!("cargo:rustc-link-lib=vulkan");
            }
            _ => (),
        }
    }

    if cfg!(feature = "cuda") {
        config.define("GGML_CUDA", "ON");
        config.define("GGML_CUDA_NCCL", "OFF");

        if cfg!(feature = "cuda-no-vmm") {
            config.define("GGML_CUDA_NO_VMM", "ON");
        }
    }

    if cfg!(feature = "rocm") {
        config.define("GGML_HIP", "ON");
    }

    if cfg!(feature = "opencl") {
        // The Qualcomm-supported GPU backend for Adreno. EMBED_KERNELS and
        // USE_ADRENO_KERNELS are ON by default upstream, so no extra defines are
        // needed for those.
        config.define("GGML_OPENCL", "ON");

        // ggml-opencl/CMakeLists.txt runs `find_package(OpenCL REQUIRED)`. When
        // cross-compiling (e.g. Android, whose NDK ships no OpenCL SDK) CMake's
        // FindOpenCL can't locate one, so let the caller hand us the header dir
        // and the import library directly — FindOpenCL skips its own search when
        // these result variables are already set.
        println!("cargo:rerun-if-env-changed=OPENCL_INCLUDE_DIR");
        println!("cargo:rerun-if-env-changed=OPENCL_LIBRARY");
        if let Ok(include_dir) = env::var("OPENCL_INCLUDE_DIR") {
            config.define("OpenCL_INCLUDE_DIR", include_dir);
        }
        if let Ok(library) = env::var("OPENCL_LIBRARY") {
            config.define("OpenCL_LIBRARY", library);
        }

        // The backend embeds its kernels at build time with a Python helper
        // (`find_package(Python3 REQUIRED)`); allow pinning the interpreter so a
        // cross-build doesn't pick a broken stub `python3` (e.g. the Windows
        // Store alias). When unset, CMake's FindPython3 runs as usual.
        println!("cargo:rerun-if-env-changed=PYTHON3_EXECUTABLE");
        if let Ok(python3) = env::var("PYTHON3_EXECUTABLE") {
            config.define("Python3_EXECUTABLE", python3);
        }

        // The final `-lOpenCL` link is left to the top-level crate (mirroring how
        // the Android branch above leaves `-lvulkan` to it), keeping this fork
        // minimal: at runtime the device's own ICD provides the implementation.
    }

    if cfg!(feature = "mkl") {
        assert_eq!(
            target_arch, "x86_64",
            "The `mkl` feature requires an x86_64 target; Intel MKL is unavailable for {target_arch}."
        );
        config.define("GGML_BLAS", "ON");
        config.define("GGML_BLAS_VENDOR", "Intel10_64lp");
    }

    // Android doesn't have OpenMP support AFAICT and openmp is a default feature. Do this here
    // rather than modifying the defaults in Cargo.toml just in case someone enables the OpenMP feature
    // and tries to build for Android anyway.
    if cfg!(feature = "openmp") && !matches!(target_os, TargetOs::Android | TargetOs::Emscripten) {
        config.define("GGML_OPENMP", "ON");
    } else {
        config.define("GGML_OPENMP", "OFF");
    }

    // WebGPU is only supported on WASM targets (or JS targets, but Rust no
    // longer has any of those).
    if cfg!(feature = "webgpu") && matches!(target_os, TargetOs::Emscripten) {
        // NOTE: We could set `EMDAWNWEBGPU_DIR` here as well in the future,
        // though for now `--use-port=emdawnwebgpu` is probably sufficient.
        config.define("GGML_WEBGPU", "ON");
    } else {
        config.define("GGML_WEBGPU", "OFF");
    }

    if cfg!(feature = "mtmd") {
        config.define("LLAMA_BUILD_MTMD", "ON");
    }

    if cfg!(feature = "system-ggml") {
        config.define("LLAMA_USE_SYSTEM_GGML", "ON");
    }

    if cfg!(feature = "dynamic-backends") {
        // Pre-create the backends directory so CMake can install MODULE libs there.
        // GGML_BACKEND_DIR causes backends to install to this known path instead of
        // CMAKE_INSTALL_BINDIR, making them easy to locate in downstream build scripts.
        let backends_dir = out_dir.join("backends");
        std::fs::create_dir_all(&backends_dir).unwrap();
        config.define("GGML_BACKEND_DL", "ON");
        config.define("GGML_CPU_ALL_VARIANTS", "ON");
        config.define("GGML_BACKEND_DIR", backends_dir.to_str().unwrap());
        // BUILD_SHARED_LIBS=ON is already set above via the dynamic-link feature.
        println!(
            "cargo:rustc-env=GGML_BACKENDS_DIR={}",
            backends_dir.display()
        );

        // Expose backends dir to direct dependencies as `DEP_LLAMA_BACKENDS_DIR`.
        println!("cargo:backends_dir={}", out_dir.join("backends").display());
    }

    // General
    config
        .profile(&profile)
        .very_verbose(std::env::var("CMAKE_VERBOSE").is_ok()) // Not verbose by default
        .always_configure(false);

    let build_dir = config.build();

    // The CMake build installs a ggml package config. Tell the dependent crates where it
    // is, in the DEP_LLAMA_GGML_CMAKE_DIR variable. A dependent crate that also builds
    // ggml can put this path in CMAKE_PREFIX_PATH and use this ggml. Then there is only
    // one ggml in the program. Two copies of ggml in one program cause duplicate symbols.
    for libdir in ["lib64", "lib"] {
        let cmake_dir = out_dir.join(libdir).join("cmake");
        if cmake_dir.join("ggml").is_dir() {
            println!("cargo:ggml_cmake_dir={}", cmake_dir.display());
            break;
        }
    }

    // Search paths
    println!(
        "cargo:rustc-link-search=native={}",
        out_dir.join("lib").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        out_dir.join("lib64").display()
    );
    println!("cargo:rustc-link-search=native={}", build_dir.display());

    if cfg!(feature = "system-ggml") {
        // Extract library directory from CMake's found GGML package
        let cmake_cache = build_dir.join("build").join("CMakeCache.txt");
        if let Ok(cache_contents) = std::fs::read_to_string(&cmake_cache) {
            let mut ggml_lib_dirs = std::collections::HashSet::new();

            // Parse CMakeCache.txt to find where GGML libraries were found
            for line in cache_contents.lines() {
                if line.starts_with("GGML_LIBRARY:")
                    || line.starts_with("GGML_BASE_LIBRARY:")
                    || line.starts_with("GGML_CPU_LIBRARY:")
                {
                    if let Some(lib_path) = line.split('=').nth(1) {
                        if let Some(parent) = Path::new(lib_path).parent() {
                            ggml_lib_dirs.insert(parent.to_path_buf());
                        }
                    }
                }
            }

            // Add each unique library directory to the search path
            for lib_dir in ggml_lib_dirs {
                println!("cargo:rustc-link-search=native={}", lib_dir.display());
                debug_log!("Added system GGML library path: {}", lib_dir.display());
            }
        }
    }

    if cfg!(feature = "cuda") && !build_shared_libs {
        // Re-run build script if CUDA_PATH environment variable changes
        println!("cargo:rerun-if-env-changed=CUDA_PATH");

        // Add CUDA library directories to the linker search path
        for lib_dir in find_cuda_helper::find_cuda_lib_dirs() {
            println!("cargo:rustc-link-search=native={}", lib_dir.display());
        }

        // Platform-specific linking
        if cfg!(target_os = "windows") {
            // ✅ On Windows, use dynamic linking.
            // Static linking is problematic because NVIDIA does not provide culibos.lib,
            // and static CUDA libraries (like cublas_static.lib) are usually not shipped.

            println!("cargo:rustc-link-lib=cudart"); // Links to cudart64_*.dll
            println!("cargo:rustc-link-lib=cublas"); // Links to cublas64_*.dll
            println!("cargo:rustc-link-lib=cublasLt"); // Links to cublasLt64_*.dll

            // Link to CUDA driver API (nvcuda.dll via cuda.lib)
            if !cfg!(feature = "cuda-no-vmm") {
                println!("cargo:rustc-link-lib=cuda");
            }
        } else {
            // ✅ On non-Windows platforms (e.g., Linux), static linking is preferred and supported.
            // Static libraries like cudart_static and cublas_static depend on culibos.

            println!("cargo:rustc-link-lib=static=cudart_static");
            println!("cargo:rustc-link-lib=static=cublas_static");
            println!("cargo:rustc-link-lib=static=cublasLt_static");

            // Link to CUDA driver API (libcuda.so)
            if !cfg!(feature = "cuda-no-vmm") {
                println!("cargo:rustc-link-lib=cuda");
            }

            // culibos is required when statically linking cudart_static
            println!("cargo:rustc-link-lib=static=culibos");
        }
    }

    if cfg!(feature = "rocm") && !build_shared_libs {
        // Re-run build script if ROCM_PATH environment variable changes
        println!("cargo:rerun-if-env-changed=ROCM_PATH");
        println!("cargo:rerun-if-env-changed=HIP_PATH");

        // Find ROCm installation
        let rocm_path = env::var("ROCM_PATH")
            .or_else(|_| env::var("HIP_PATH"))
            .unwrap_or_else(|_| {
                if cfg!(target_os = "windows") {
                    "C:\\Program Files\\AMD\\ROCm".to_string()
                } else {
                    "/opt/rocm".to_string()
                }
            });

        let rocm_lib = Path::new(&rocm_path).join("lib");
        if !rocm_lib.exists() {
            panic!(
                "ROCm libraries not found at: {}\n\
                 Please install ROCm or set ROCM_PATH/HIP_PATH environment variable.\n\
                 Download from: https://rocm.docs.amd.com/",
                rocm_lib.display()
            );
        }

        println!("cargo:rustc-link-search=native={}", rocm_lib.display());

        // Link ROCm libraries
        println!("cargo:rustc-link-lib=dylib=amdhip64");
        println!("cargo:rustc-link-lib=dylib=rocblas");
        println!("cargo:rustc-link-lib=dylib=hipblas");
    }

    if cfg!(feature = "mkl") && !build_shared_libs {
        println!("cargo:rerun-if-env-changed=MKLROOT");

        let mkl_root = env::var("MKLROOT")
            .expect("Intel MKL not found. Please install Intel oneAPI/MKL and set MKLROOT.");

        let mut found = false;
        for sub in ["lib/intel64", "lib"] {
            let dir = Path::new(&mkl_root).join(sub);
            if dir.is_dir() {
                println!("cargo:rustc-link-search=native={}", dir.display());
                found = true;
            }
        }
        assert!(
            found,
            "No MKL library directory found under MKLROOT={mkl_root}"
        );

        println!("cargo:rustc-link-lib=dylib=mkl_rt");
    }

    // mtmd s'appuie sur deux bibliothèques internes : hachage, et lecture d'images (wuffs,
    // ajoutée à llama.cpp après la version suivie par llama-cpp-rs).
    if cfg!(feature = "mtmd") && !build_shared_libs {
        for nom in ["hash", "wuffs"] {
            let dir = build_dir.join("build").join("vendor").join(nom).join("**");
            let libs = extract_lib_names(&dir, &target_os, false);
            assert_eq!(
                libs.len(),
                1,
                "unknown vendor-{nom} archive found in {dir:?}: {libs:?}",
            );
            let lib = &libs[0];
            println!(
                "cargo:rustc-link-search=native={}",
                lib.parent().unwrap().display()
            );
            println!("cargo:rustc-link-lib=static={}", lib_name(lib));
        }
    }

    // Link libraries
    let llama_libs_kind = if build_shared_libs
        || (cfg!(feature = "system-ggml") && !cfg!(feature = "system-ggml-static"))
    {
        "dylib"
    } else {
        "static"
    };

    let llama_libs = extract_lib_names(&out_dir.join("lib*"), &target_os, build_shared_libs);

    assert_ne!(llama_libs.len(), 0);

    let common_lib_dir = out_dir.join("build").join("common");
    if cfg!(feature = "common") && common_lib_dir.is_dir() {
        println!(
            "cargo:rustc-link-search=native={}",
            common_lib_dir.display()
        );
        let mut common_search_dirs = vec![common_lib_dir.clone()];
        let common_profile_dir = common_lib_dir.join(&profile);
        if common_profile_dir.is_dir() {
            println!(
                "cargo:rustc-link-search=native={}",
                common_profile_dir.display()
            );
            common_search_dirs.push(common_profile_dir);
        }

        if library_file_exists(
            &common_search_dirs,
            "llama-common",
            build_shared_libs,
            &target_os,
        ) {
            println!("cargo:rustc-link-lib={llama_libs_kind}=llama-common");
            if library_file_exists(
                &common_search_dirs,
                "llama-common-base",
                build_shared_libs,
                &target_os,
            ) {
                println!("cargo:rustc-link-lib={llama_libs_kind}=llama-common-base");
            }
        } else if library_file_exists(&common_search_dirs, "common", build_shared_libs, &target_os)
        {
            println!("cargo:rustc-link-lib={llama_libs_kind}=common");
        } else {
            println!(
                "cargo:warning=common feature was enabled, but no common library was found in {}",
                common_lib_dir.display()
            );
        }
    }

    if cfg!(feature = "system-ggml") {
        println!("cargo:rustc-link-lib={llama_libs_kind}=ggml");
        println!("cargo:rustc-link-lib={llama_libs_kind}=ggml-base");
        println!("cargo:rustc-link-lib={llama_libs_kind}=ggml-cpu");
    }
    for lib in llama_libs {
        let link = format!(
            "cargo:rustc-link-lib={}={}",
            llama_libs_kind,
            lib_name(&lib)
        );
        debug_log!("LINK {link}",);
        println!("{link}",);
    }

    // OpenMP
    if cfg!(feature = "openmp") {
        let openmp_lib = if target_triple.contains("gnu")
            || target_triple.contains("netbsd")
            || target_triple.contains("dragonfly")
        {
            Some("gomp")
        } else if target_triple.contains("freebsd") || target_triple.contains("openbsd") {
            Some("omp")
        } else {
            None
        };

        if let Some(lib) = openmp_lib {
            if cfg!(feature = "static-openmp") {
                emit_compiler_static_archive_search_path(&format!("lib{lib}.a"));
                println!("cargo:rustc-link-lib=static={lib}");
            } else {
                println!("cargo:rustc-link-lib={lib}");
            }
        }
    }

    match target_os {
        TargetOs::Windows(WindowsVariant::Msvc) => {
            println!("cargo:rustc-link-lib=advapi32");
            // clang-cl compiles with LLVM OpenMP, which doesn't auto-link its
            // runtime like cl.exe does with vcomp.
            if cfg!(feature = "openmp") && cc::Build::new().get_compiler().is_like_clang_cl() {
                emit_compiler_static_archive_search_path("libomp.lib");
                if cfg!(feature = "static-openmp") {
                    println!("cargo:rustc-link-lib=static=libomp");
                } else {
                    println!("cargo:rustc-link-lib=libomp");
                }
            }
            let lib_is_debug = profile.eq_ignore_ascii_case("debug");
            if lib_is_debug {
                if static_crt {
                    println!("cargo:rustc-link-lib=libcmtd");
                } else {
                    println!("cargo:rustc-link-lib=dylib=msvcrtd");
                }
            }
        }
        TargetOs::Linux
        | TargetOs::Bsd(BSDVariant::NetBSD)
        | TargetOs::Bsd(BSDVariant::DragonFlyBSD) => {
            if cfg!(feature = "static-stdcxx") {
                emit_compiler_static_archive_search_path("libstdc++.a");
                println!("cargo:rustc-link-lib=static=stdc++");
            } else {
                println!("cargo:rustc-link-lib=dylib=stdc++");
            }
        }
        TargetOs::Bsd(BSDVariant::FreeBSD) | TargetOs::Bsd(BSDVariant::OpenBSD) => {
            if cfg!(feature = "static-stdcxx") {
                emit_compiler_static_archive_search_path("libc++.a");
                println!("cargo:rustc-link-lib=static=c++");
            } else {
                println!("cargo:rustc-link-lib=dylib=c++");
            }
        }
        TargetOs::Apple(ref variant) => {
            println!("cargo:rustc-link-lib=framework=Foundation");
            // watchOS has no Metal; skip the Metal frameworks there.
            if !matches!(variant, AppleVariant::WatchOS) {
                println!("cargo:rustc-link-lib=framework=Metal");
                println!("cargo:rustc-link-lib=framework=MetalKit");
            }
            println!("cargo:rustc-link-lib=framework=Accelerate");
            println!("cargo:rustc-link-lib=c++");
        }
        TargetOs::Android => {
            if cfg!(feature = "static-stdcxx") {
                println!("cargo:rustc-link-lib=c++_static");
                println!("cargo:rustc-link-lib=c++abi");
            } else if cfg!(feature = "shared-stdcxx") {
                println!("cargo:rustc-link-lib=c++_shared");
            }
            // When neither feature is set, the cc crate handles C++ stdlib
            // linking automatically (defaults to c++_shared on Android).
        }
        TargetOs::Emscripten => {
            // Emscripten handles all C++ stdlib linking internally via emcc.
        }
        _ => (),
    }
}

fn rebuild_if_changed(path: impl AsRef<Path>) {
    println!("cargo:rerun-if-changed={}", path.as_ref().display());
}
