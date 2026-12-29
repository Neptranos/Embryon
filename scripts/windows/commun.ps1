# Fonctions et chemins partagés par les scripts Windows d'Embryon.
# Compatible Windows PowerShell 5.1 (celui fourni avec Windows 11) et PowerShell 7.

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

# Mode portable (dossier « donnees » à la racine) : fixe EMBRYON_HOME, TEMP, outils… avant la suite.
. (Join-Path $PSScriptRoot 'portable.ps1')

# Mêmes emplacements que dans crates/embryon-core/src/config.rs.
if ($env:EMBRYON_HOME) { $EmbryonHome = $env:EMBRYON_HOME }
else { $EmbryonHome = Join-Path $env:LOCALAPPDATA 'Embryon' }
# EMBRYON_MODELES permet de partager les modèles (~27 Go) entre plusieurs dossiers de données (ex. CI).
if ($env:EMBRYON_MODELES) { $ModelsDir = $env:EMBRYON_MODELES }
else { $ModelsDir = Join-Path $EmbryonHome 'modeles' }
$FabricDir = Join-Path $EmbryonHome 'outils\qvac-fabric'
$EmbryonExe = Join-Path $RepoRoot 'target\release\embryon.exe'

# Version figée de QVAC Fabric (fork de llama.cpp avec entraînement LoRA en Vulkan).
# Gemma 4 (dense et MoE) y est annoncé compatible pour l'entraînement LoRA.
$FabricRepo = 'https://github.com/tetherto/qvac-fabric-llm.cpp.git'
$FabricCommit = 'e89ce354fa05f9452221c77c4175eb7bf6997e34'

# Modèles : dépôt Hugging Face, motif du fichier distant, nom local (celui attendu par embryon.toml).
$ModelesConnus = @{
    'lora'    = @{ Depot = 'unsloth/gemma-4-E2B-it-GGUF';     Fichier = '*E2B-it-Q8_0.gguf';            Nom = 'gemma-4-E2B-it-Q8_0.gguf' }
    'reflexe' = @{ Depot = 'unsloth/gemma-4-E4B-it-GGUF';     Fichier = '*E4B-it-Q8_0.gguf';            Nom = 'gemma-4-E4B-it-Q8_0.gguf' }
    'coeur'   = @{ Depot = 'unsloth/gemma-4-26B-A4B-it-GGUF'; Fichier = '*26B-A4B-it-UD-Q3_K_XL.gguf'; Nom = 'gemma-4-26B-A4B-it-UD-Q3_K_XL.gguf' }
    'memoire' = @{ Depot = 'gpustack/bge-m3-gguf';            Fichier = '*Q8_0.gguf';                  Nom = 'bge-m3-Q8_0.gguf' }
    # Projecteurs d'images (lecture de photos et de documents scannés).
    'vision-coeur'   = @{ Depot = 'unsloth/gemma-4-26B-A4B-it-GGUF'; Fichier = 'mmproj-F16.gguf'; Nom = 'mmproj-gemma-4-26B-A4B-it-F16.gguf' }
    # Petit modèle qui devine les mots suivants, vérifiés par le cœur : réponses écrites plus vite.
    'assistant'      = @{ Depot = 'unsloth/gemma-4-26B-A4B-it-GGUF'; Fichier = 'mtp-gemma-4-26B-A4B-it.gguf'; Nom = 'mtp-gemma-4-26B-A4B-it.gguf' }
    # Cœur au choix : Qwen4-35B-A3B (Apache 2.0, ~28 Go sur le disque). Les experts viennent
    # d'ISTA-DASLab ; le second morceau, la table de n-grammes, est celui d'Unsloth, renommé.
    'coeur-qwen4'        = @{ Depot = 'ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF'; Fichier = '*GSQ-RCO-IQ3_XXS-00001-of-00002.gguf'; Nom = 'Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf' }
    'coeur-qwen4-table'  = @{ Depot = 'unsloth/Qwen4-35B-A3B-GGUF'; Dossier = 'UD-IQ3_XXS'; Fichier = '*-00002-of-00002.gguf'; Nom = 'Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00002-of-00002.gguf' }
    'vision-coeur-qwen4' = @{ Depot = 'ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF'; Fichier = 'mmproj-*BF16.gguf'; Nom = 'mmproj-Qwen4-35B-A3B-BF16.gguf' }
    'vision-reflexe' = @{ Depot = 'unsloth/gemma-4-E4B-it-GGUF';     Fichier = 'mmproj-F16.gguf'; Nom = 'mmproj-gemma-4-E4B-it-F16.gguf' }
}

# SQLCipher (mémoire chiffrée) embarque OpenSSL, dont la compilation demande Strawberry Perl
# (le Perl fourni avec Git ne suffit pas).
function Use-StrawberryPerl {
    if ($ModePortable) {
        # Mode portable : seulement le Perl rangé dans donnees\outils.
        $p = Join-Path $PortableDir 'outils\perl\perl\bin\perl.exe'
        if (Test-Path $p) { $env:OPENSSL_SRC_PERL = $p; return $true }
        return $false
    }
    foreach ($p in @('C:\Strawberry\perl\bin\perl.exe', (Join-Path $env:ProgramFiles 'Strawberry\perl\bin\perl.exe'))) {
        if (Test-Path $p) { $env:OPENSSL_SRC_PERL = $p; return $true }
    }
    return $false
}

function Write-Titre([string] $t) { Write-Host ''; Write-Host "=== $t ===" -ForegroundColor Cyan }
function Write-Etape([string] $t) { Write-Host "  > $t" -ForegroundColor Yellow }
function Write-Ok([string] $t) { Write-Host "  OK $t" -ForegroundColor Green }

function Test-Commande([string] $nom) { [bool](Get-Command $nom -ErrorAction SilentlyContinue) }

# Recharge le PATH après une installation (sans rouvrir la fenêtre).
function Update-Path {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $cargo = Join-Path $env:USERPROFILE '.cargo\bin'
    $env:Path = (@($machine, $user, $cargo) | Where-Object { $_ }) -join ';'
    Set-EnvPortable   # les outils portables restent devant
}

function Get-VulkanSdk {
    foreach ($scope in 'Process', 'User', 'Machine') {
        $v = [Environment]::GetEnvironmentVariable('VULKAN_SDK', $scope)
        if ($v -and (Test-Path $v)) { return $v }
    }
    if (Test-Path 'C:\VulkanSDK') {
        $d = Get-ChildItem 'C:\VulkanSDK' -Directory | Sort-Object Name -Descending | Select-Object -First 1
        if ($d) { return $d.FullName }
    }
    return $null
}

function Assert-VulkanSdk {
    $sdk = Get-VulkanSdk
    if (-not $sdk) { throw 'Vulkan SDK introuvable : lance d''abord l''étape « prerequis ».' }
    $env:VULKAN_SDK = $sdk
    $bin = Join-Path $sdk 'Bin'
    if ($env:Path -notlike "*$bin*") { $env:Path = "$bin;$env:Path" }
}

function Get-VsInstall {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { return $null }
    $p = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($p) { return ($p | Select-Object -First 1) }
    return $null
}

# Ouvre l'environnement du compilateur C++ (cl.exe) dans la session courante.
$script:VsDevShellActif = $false
function Enter-VsDevShell {
    if ($script:VsDevShellActif -or (Test-Commande cl)) { return }
    $vs = Get-VsInstall
    if (-not $vs) { throw 'Visual Studio C++ Build Tools introuvables : lance d''abord l''étape « prerequis ».' }
    Import-Module (Join-Path $vs 'Common7\Tools\Microsoft.VisualStudio.DevShell.dll')
    Microsoft.VisualStudio.DevShell\Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null
    $script:VsDevShellActif = $true
}

# Vérifie l'empreinte SHA-256 d'un fichier téléchargé ; un fichier abîmé ou modifié est effacé.
# (Sans Get-FileHash : absent quand PowerShell 7 et Windows PowerShell mélangent leurs modules.)
function Assert-Empreinte([string] $Fichier, [string] $Attendue) {
    $attendue = ($Attendue -replace '^sha256:', '').Trim().ToLower()
    if ($attendue -notmatch '^[0-9a-f]{64}$') { throw "Empreinte de $(Split-Path $Fichier -Leaf) inconnue : fichier non vérifiable." }
    $flux = [IO.File]::OpenRead($Fichier)
    try { $h = ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($flux)) -replace '-', '').ToLower() }
    finally { $flux.Dispose() }
    if ($h -ne $attendue) {
        Remove-Item -Force $Fichier
        throw "$(Split-Path $Fichier -Leaf) ne correspond pas au fichier attendu (abîmé ou modifié) : effacé. Relance le script."
    }
}

# Télécharge un fichier d'un dépôt Hugging Face, avec reprise, puis vérifie sa taille et son empreinte.
function Get-ModeleHf([string] $Depot, [string] $Fichier, [string] $Nom, [string] $Destination, [string] $Dossier = '') {
    $api = "https://huggingface.co/api/models/$Depot/tree/main"
    if ($Dossier) { $api += "/$Dossier" }
    $liste = Invoke-RestMethod -Uri $api -UseBasicParsing
    $cible = $liste | Where-Object { $_.type -eq 'file' -and $_.path -like $Fichier } | Select-Object -First 1
    if (-not $cible) {
        $dispo = ($liste | Where-Object { $_.path -like '*.gguf' } | ForEach-Object { $_.path }) -join ', '
        throw "Aucun fichier « $Fichier » dans $Depot. Disponibles : $dispo"
    }
    $taille = [int64]$cible.size
    if ($cible.lfs -and $cible.lfs.size) { $taille = [int64]$cible.lfs.size }
    $sortie = Join-Path $Destination $Nom
    if ((Test-Path $sortie) -and ((Get-Item $sortie).Length -eq $taille)) {
        Write-Ok "$Nom déjà téléchargé"
        return $sortie
    }
    $go = [math]::Round($taille / 1GB, 1)
    Write-Etape "Téléchargement de $($cible.path) ($go Go)…"
    $url = "https://huggingface.co/$Depot/resolve/main/$($cible.path)"
    $partiel = "$sortie.partiel"
    for ($essai = 1; $essai -le 5; $essai++) {
        & curl.exe -L --fail --retry 5 --retry-delay 5 -C - -o $partiel $url
        if ($LASTEXITCODE -eq 0) { break }
        Write-Etape "Coupure réseau, reprise (essai $essai/5)…"
        Start-Sleep -Seconds 5
    }
    if (-not (Test-Path $partiel) -or (Get-Item $partiel).Length -ne $taille) {
        throw "Téléchargement incomplet de $Nom. Relance le script : il reprendra où il s'est arrêté."
    }
    if ($cible.lfs -and $cible.lfs.oid) { Assert-Empreinte $partiel $cible.lfs.oid }
    Move-Item -Force $partiel $sortie
    Write-Ok "$Nom ($go Go)"
    return $sortie
}
