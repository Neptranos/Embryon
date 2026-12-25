<#
.SYNOPSIS
    Installe tout ce qu'il faut pour Embryon (phase 1) sur Windows 11.

.DESCRIPTION
    Étapes, toutes relançables sans risque (ce qui est déjà fait est sauté) :
      prerequis : Git, CMake, Ninja, LLVM, Rust, Visual Studio Build Tools (C++), Vulkan SDK (via winget),
                  listes de filtres des Shields (bloqueur du navigateur intégré), Python du bac à sable, création d'images
      fabric    : télécharge et compile QVAC Fabric (llama.cpp + entraînement LoRA) en Vulkan
      modeles   : télécharge les modèles Gemma 4 (GGUF) depuis Hugging Face
      embryon   : compile Embryon en Vulkan
      verif     : lance « embryon info »

.PARAMETER Etapes
    Étapes à exécuter, séparées par des virgules. Par défaut : toutes.

.PARAMETER Modeles
    Modèles à télécharger : lora (E2B, ~5 Go), reflexe (E4B, ~8 Go), coeur (26B-A4B, ~13 Go),
    memoire (bge-m3, ~0,6 Go), vision-coeur / vision-reflexe (lecture d'images, ~1,2 Go / ~1 Go), ou tous.

.EXAMPLE
    Double-clic sur INSTALLER.cmd à la racine du dépôt (recommandé).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\windows\installer.ps1 -Etapes modeles -Modeles coeur
#>
[CmdletBinding()]
param(
    [string[]] $Etapes = @('prerequis', 'fabric', 'modeles', 'embryon', 'verif'),
    [string[]] $Modeles = @('tous')
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest est 10x plus lent avec la barre de progression

. (Join-Path $PSScriptRoot 'commun.ps1')

# Les virgules passées depuis cmd.exe arrivent parfois en une seule chaîne.
$Etapes = @($Etapes | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim().ToLower() } | Where-Object { $_ })
$Modeles = @($Modeles | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim().ToLower() } | Where-Object { $_ })
if ($Modeles -contains 'tous') { $Modeles = @('lora', 'reflexe', 'coeur', 'memoire', 'vision-coeur', 'vision-reflexe', 'voix', 'voix-mmproj') }

Write-Titre "Installation d'Embryon"
Write-Host "Dépôt   : $RepoRoot"
Write-Host "Données : $EmbryonHome"
Write-Host "Étapes  : $($Etapes -join ', ')"

# ---------------------------------------------------------------------------
# 1. Prérequis
# ---------------------------------------------------------------------------
function Install-Prerequis {
    Write-Titre '1/5 Prérequis'
    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
        throw "winget est introuvable. Installe « App Installer » depuis le Microsoft Store, puis relance."
    }

    $paquets = @(
        @{ Id = 'Git.Git';                  Test = { Test-Commande git } },
        @{ Id = 'Kitware.CMake';            Test = { Test-Commande cmake } },
        @{ Id = 'Ninja-build.Ninja';        Test = { Test-Commande ninja } },
        @{ Id = 'LLVM.LLVM';                Test = { Test-Path (Join-Path $env:ProgramFiles 'LLVM\bin\libclang.dll') } },
        @{ Id = 'Rustlang.Rustup';          Test = { Test-Commande cargo } },
        @{ Id = 'StrawberryPerl.StrawberryPerl'; Test = { Use-StrawberryPerl } },
        # Version figée : le SDK 1.4.370.0 casse l'édition de liens de llama.cpp (LNK1181 vulkan-1.lib).
        @{ Id = 'KhronosGroup.VulkanSDK';   Test = { [bool](Get-VulkanSdk) }; Version = '1.4.363.1' }
    )
    foreach ($p in $paquets) {
        if (& $p.Test) {
            Write-Ok "$($p.Id) déjà installé"
            continue
        }
        Write-Etape "Installation de $($p.Id)…"
        $version = @()
        if ($p.Version) { $version = @('--version', $p.Version) }
        winget install --id $p.Id --exact @version --silent --accept-package-agreements --accept-source-agreements --disable-interactivity
        if ($LASTEXITCODE -ne 0 -and $p.Version -and $LASTEXITCODE -ne -1978335189) {
            Write-Host "  ! Version $($p.Version) indisponible, installation de la dernière version." -ForegroundColor Yellow
            winget install --id $p.Id --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity
        }
        if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne -1978335189) {  # -1978335189 = déjà installé
            throw "winget n'a pas pu installer $($p.Id) (code $LASTEXITCODE)."
        }
        Update-Path
    }

    # Visual Studio Build Tools avec le compilateur C++ (nécessaire à Rust et à llama.cpp).
    if (Get-VsInstall) {
        Write-Ok 'Visual Studio C++ Build Tools déjà installés'
    } else {
        Write-Etape 'Installation de Visual Studio 2022 Build Tools (C++)… (10-20 min)'
        winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity `
            --override '--wait --quiet --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        if (-not (Get-VsInstall)) { throw 'Visual Studio Build Tools ne sont pas détectés après installation.' }
    }

    Update-Path
    if (Test-Commande rustup) {
        rustup default stable-x86_64-pc-windows-msvc | Out-Null
        Write-Ok "Rust : $(rustc --version)"
    }

    $llvm = Join-Path $env:ProgramFiles 'LLVM\bin'
    if ((Test-Path $llvm) -and -not $env:LIBCLANG_PATH) {
        [Environment]::SetEnvironmentVariable('LIBCLANG_PATH', $llvm, 'User')
        $env:LIBCLANG_PATH = $llvm
        Write-Ok "LIBCLANG_PATH = $llvm"
    }
    $sdk = Get-VulkanSdk
    if ($sdk) { Write-Ok "Vulkan SDK : $sdk" }

    # Navigateur intégré : moteur WebView2 (déjà dans Windows 11) + listes de filtres des Shields de Brave.
    & (Join-Path $PSScriptRoot 'filtres.ps1') -Force
    # Bac à sable : Python compilé en WebAssembly (exécution de code isolée).
    # Création d'images : stable-diffusion.cpp (Vulkan) + Z-Image-Turbo (~6 Go).
    try { & (Join-Path $PSScriptRoot 'images.ps1') } catch { Write-Host "  ! Création d'images : $($_.Exception.Message) (relance INSTALLER.cmd plus tard)" -ForegroundColor DarkYellow }
    try { & (Join-Path $PSScriptRoot 'bac-a-sable.ps1') } catch { Write-Host "  ! Python du bac à sable : $($_.Exception.Message) (relance INSTALLER.cmd plus tard)" -ForegroundColor DarkYellow }
    try { & (Join-Path $PSScriptRoot 'sons.ps1') } catch { Write-Host "  ! Sons ambiants : $($_.Exception.Message) (relance INSTALLER.cmd plus tard)" -ForegroundColor DarkYellow }
    # Évolution autonome : exercices de programmation ouverts (MBPP, HumanEval) avec leurs tests.
    try { & (Join-Path $PSScriptRoot 'evolution.ps1') } catch { Write-Host "  ! Exercices de code : $($_.Exception.Message) (relance INSTALLER.cmd plus tard)" -ForegroundColor DarkYellow }
}

# ---------------------------------------------------------------------------
# 2. QVAC Fabric (llama.cpp + entraînement LoRA en Vulkan)
# ---------------------------------------------------------------------------
function Install-Fabric {
    Write-Titre '2/5 QVAC Fabric (entraînement LoRA en Vulkan)'
    $bin = Join-Path $FabricDir 'bin'
    $exe = Join-Path $bin 'llama-finetune-lora.exe'
    $stamp = Join-Path $bin 'commit.txt'
    if ((Test-Path $exe) -and (Test-Path $stamp) -and ((Get-Content $stamp -Raw).Trim() -eq $FabricCommit)) {
        Write-Ok "Déjà compilé ($FabricCommit)"
        return
    }
    Assert-VulkanSdk
    Enter-VsDevShell

    $src = Join-Path $FabricDir 'src'
    if (-not (Test-Path (Join-Path $src '.git'))) {
        Write-Etape "Téléchargement des sources ($FabricRepo)…"
        New-Item -ItemType Directory -Force -Path $src | Out-Null
        git -C $src init -q
        git -C $src remote add origin $FabricRepo
    }
    Write-Etape "Version figée : $FabricCommit"
    git -C $src fetch -q --depth 1 origin $FabricCommit
    if ($LASTEXITCODE -ne 0) { throw 'git fetch a échoué.' }
    git -C $src checkout -q --force FETCH_HEAD
    if ($LASTEXITCODE -ne 0) { throw 'git checkout a échoué.' }

    $build = Join-Path $FabricDir 'build'
    Write-Etape 'Configuration CMake (Vulkan)…'
    cmake -S $src -B $build -G Ninja -DCMAKE_BUILD_TYPE=Release `
        -DGGML_VULKAN=ON -DLLAMA_CURL=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_SERVER=OFF -DBUILD_SHARED_LIBS=ON
    if ($LASTEXITCODE -ne 0) { throw 'La configuration CMake a échoué.' }

    Write-Etape 'Compilation (5-15 min)…'
    $cibles = @('llama-finetune-lora', 'llama-bench', 'llama-export-lora')
    cmake --build $build --config Release --target $cibles -j $env:NUMBER_OF_PROCESSORS
    if ($LASTEXITCODE -ne 0) { throw 'La compilation de QVAC Fabric a échoué.' }

    New-Item -ItemType Directory -Force -Path $bin | Out-Null
    Get-ChildItem (Join-Path $build 'bin') -File | Where-Object { $_.Extension -in '.exe', '.dll' } |
        Copy-Item -Destination $bin -Force
    Set-Content -Path $stamp -Value $FabricCommit -Encoding ASCII
    if (-not (Test-Path $exe)) { throw "llama-finetune-lora.exe absent après compilation." }
    Write-Ok "Outils installés dans $bin"
}

# ---------------------------------------------------------------------------
# 3. Modèles
# ---------------------------------------------------------------------------
function Install-Modeles {
    Write-Titre '3/5 Modèles Gemma 4'
    New-Item -ItemType Directory -Force -Path $ModelsDir | Out-Null
    foreach ($nom in $Modeles) {
        if (-not $ModelesConnus.ContainsKey($nom)) { throw "Modèle inconnu : $nom (choix : $($ModelesConnus.Keys -join ', '), tous)" }
        $m = $ModelesConnus[$nom]
        Get-ModeleHf -Depot $m.Depot -Fichier $m.Fichier -Nom $m.Nom -Destination $ModelsDir | Out-Null
    }
}

# ---------------------------------------------------------------------------
# 4. Embryon
# ---------------------------------------------------------------------------
function Install-Embryon {
    Write-Titre '4/5 Compilation d''Embryon (Vulkan)'
    Assert-VulkanSdk
    Enter-VsDevShell
    if (-not (Use-StrawberryPerl)) { throw 'Strawberry Perl introuvable (nécessaire à la mémoire chiffrée) : lance d''abord l''étape « prerequis ».' }
    # Ninja plutôt que MSBuild : avec MSBuild en parallèle, l'étape « install » du
    # sous-projet vulkan-shaders-gen de llama.cpp peut partir avant sa configuration
    # (vu en CI avec Visual Studio 18 : « Not a file: …/cmake_install.cmake »).
    if (Test-Commande ninja) { $env:CMAKE_GENERATOR = 'Ninja' }
    Push-Location $RepoRoot
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw 'La compilation d''Embryon a échoué.' }
    } finally { Pop-Location }
    Write-Ok "Embryon compilé : $EmbryonExe"
}

# ---------------------------------------------------------------------------
# 5. Vérification
# ---------------------------------------------------------------------------
function Invoke-Verif {
    Write-Titre '5/5 Vérification'
    if (-not (Test-Path $EmbryonExe)) { throw "embryon.exe introuvable : lance d'abord l'étape « embryon »." }
    & $EmbryonExe info
}

foreach ($e in $Etapes) {
    switch ($e) {
        'prerequis' { Install-Prerequis }
        'fabric'    { Install-Fabric }
        'modeles'   { Install-Modeles }
        'embryon'   { Install-Embryon }
        'verif'     { Invoke-Verif }
        default     { throw "Étape inconnue : $e" }
    }
}

Write-Titre 'Installation terminée'
Write-Host 'Prochaine étape : double-clic sur TESTER.cmd (test LoRA + mesure de vitesse).'
