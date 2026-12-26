# ============================================================================
#  MODE PORTABLE : tout Embryon reste dans son propre dossier
# ============================================================================
# Si un dossier « donnees » existe à la racine du dépôt (ex. L:\Embryon\donnees),
# Embryon n'écrit plus rien ailleurs :
#   - données, modèles, experts, coffre   → donnees\
#   - outils de compilation (CMake, Ninja, LLVM, Perl, kit Vulkan, Rust) → donnees\outils\
#   - fichiers temporaires                → donnees\tmp\
# Aucun outil n'est installé dans Windows (pas de winget, rien dans Program Files).
# Sans dossier « donnees », rien ne change : %LOCALAPPDATA%\Embryon comme avant.
# Ce fichier est lu par commun.ps1, avant le calcul des chemins.

# EMBRYON_PORTABLE (posée par le runner GPU) désigne le dossier « donnees » quand le dépôt
# est ailleurs (copie de travail de GitHub Actions) : on réutilise alors les mêmes outils.
if ($env:EMBRYON_PORTABLE) { $PortableDir = $env:EMBRYON_PORTABLE }
else { $PortableDir = Join-Path $RepoRoot 'donnees' }
$ModePortable = Test-Path -LiteralPath $PortableDir -PathType Container

# ----------------------------------------------------------------------------
#  Versions figées des outils portables (récentes et stables)
# ----------------------------------------------------------------------------
$OutilsPortablesVersions = @{
    CMake  = @{ Version = '4.5.1';    Url = 'https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-windows-x86_64.zip'
                Sha256 = 'bfe6eadb245dc8213e0d3feea316b520cb2aae92f5667ffd76059ba6b05c430c' }
    Ninja  = @{ Version = '1.13.2';   Url = 'https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-win.zip'
                Sha256 = '07fc8261b42b20e71d1720b39068c2e14ffcee6396b76fb7a795fb460b78dc65' }
    # Seuls libclang.dll et les en-têtes de clang sont gardés (bindgen) : ~100 Mo au lieu de 3 Go.
    LLVM   = @{ Version = '23.1.7';   Url = 'https://github.com/llvm/llvm-project/releases/download/llvmorg-23.1.7/clang+llvm-23.1.7-x86_64-pc-windows-msvc.tar.xz'
                Sha256 = '3e54d03209f260e806a303304766ce1c8451b931f846fbfb94938416c632eac0' }
    Perl   = @{ Version = '5.42.3.1'; Url = 'https://github.com/StrawberryPerl/Perl-Dist-Strawberry/releases/download/SP_54231_64bit/strawberry-perl-5.42.3.1-64bit-portable.zip'
                Sha256 = '6a081a811781c30aca51dbc036afd93092af91e3297901f02c17043795a10690' }
    # Même version figée que pour winget (1.4.370.0 casse l'édition de liens de llama.cpp).
    Vulkan = @{ Version = '1.4.363.1'; Url = 'https://sdk.lunarg.com/sdk/download/1.4.363.1/windows/vulkansdk-windows-X64-1.4.363.1.exe' }
    Rust   = @{ Version = 'stable';   Url = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' }
}

# ----------------------------------------------------------------------------
#  Variables d'environnement (pour ce processus seulement, rien d'enregistré)
# ----------------------------------------------------------------------------
function Get-CheminsPortables {
    $o = Join-Path $PortableDir 'outils'
    return @(
        (Join-Path $o 'cargo\bin'),
        (Join-Path $o 'cmake\bin'),
        (Join-Path $o 'ninja'),
        (Join-Path $o 'vulkan\Bin'),
        (Join-Path $o 'llvm\bin'),
        (Join-Path $o 'ffmpeg\bin')
    )
}

function Set-EnvPortable {
    if (-not $ModePortable) { return }
    $o = Join-Path $PortableDir 'outils'
    # Le runner GPU fixe son propre EMBRYON_HOME (données de test séparées) : on le respecte.
    if (-not $env:EMBRYON_HOME) { $env:EMBRYON_HOME = $PortableDir }
    $env:RUSTUP_HOME = Join-Path $o 'rustup'
    $env:CARGO_HOME = Join-Path $o 'cargo'
    $tmp = Join-Path $PortableDir 'tmp'
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    $env:TEMP = $tmp
    $env:TMP = $tmp
    $vk = Join-Path $o 'vulkan'
    if (Test-Path (Join-Path $vk 'Include\vulkan\vulkan.h')) { $env:VULKAN_SDK = $vk }
    $llvm = Join-Path $o 'llvm\bin'
    if (Test-Path (Join-Path $llvm 'libclang.dll')) { $env:LIBCLANG_PATH = $llvm }
    $perl = Join-Path $o 'perl\perl\bin\perl.exe'
    if (Test-Path $perl) { $env:OPENSSL_SRC_PERL = $perl }
    $ajout = @(Get-CheminsPortables | Where-Object { (Test-Path $_) -and ($env:Path -notlike "*$_*") })
    if ($ajout.Count) { $env:Path = (($ajout + @($env:Path)) -join ';') }
}

Set-EnvPortable
