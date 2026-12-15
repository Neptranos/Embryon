<#
.SYNOPSIS
    Installe la création d'images d'Embryon : stable-diffusion.cpp (Vulkan) et Z-Image-Turbo.

.DESCRIPTION
    - sd-cli.exe : dernière version publiée de github.com/leejet/stable-diffusion.cpp (MIT), Vulkan.
    - Modèles (Hugging Face, ~6 Go) : Z-Image-Turbo GGUF (Apache 2.0), son encodeur de texte
      Qwen3-4B-Instruct-2507 GGUF (Apache 2.0) et le VAE de FLUX (Apache 2.0).
    Relançable sans risque : ce qui est déjà là est gardé.
#>
[CmdletBinding()]
param([switch] $Force, [switch] $SansModeles)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Outils = Join-Path $EmbryonHome 'outils\stable-diffusion'
$Modeles = Join-Path $EmbryonHome 'modeles\images'
New-Item -ItemType Directory -Force -Path $Outils, $Modeles | Out-Null

# 1. stable-diffusion.cpp (Vulkan)
$Cli = Join-Path $Outils 'sd-cli.exe'
if ($Force -or -not (Test-Path $Cli)) {
    $rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/leejet/stable-diffusion.cpp/releases/latest' -Headers @{ 'User-Agent' = 'embryon-installer' }
    $asset = $rel.assets | Where-Object { $_.name -like '*win*vulkan*x64*.zip' } | Select-Object -First 1
    if (-not $asset) { throw "Pas d'archive Windows Vulkan dans la version $($rel.tag_name) de stable-diffusion.cpp." }
    Write-Etape "Téléchargement de $($asset.name)…"
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "embryon-sd-$PID"
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    try {
        $zip = Join-Path $tmp $asset.name
        Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip -UseBasicParsing
        Expand-Archive -Path $zip -DestinationPath (Join-Path $tmp 'x') -Force
        $exe = Get-ChildItem (Join-Path $tmp 'x') -Recurse -Include 'sd-cli.exe', 'sd.exe' | Select-Object -First 1
        if (-not $exe) { throw "sd-cli.exe introuvable dans $($asset.name)." }
        Copy-Item (Join-Path $exe.DirectoryName '*') $Outils -Recurse -Force
        if ($exe.Name -ne 'sd-cli.exe') { Copy-Item (Join-Path $Outils $exe.Name) $Cli -Force }
    } finally { Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp }
    Write-Ok "stable-diffusion.cpp $($rel.tag_name) : $Outils"
} else { Write-Ok 'stable-diffusion.cpp déjà présent' }

if ($SansModeles) { return }

# 2. Modèles : on choisit le fichier dans la liste du dépôt Hugging Face.
function Get-FichierHf([string] $Depot, [string[]] $Motifs, [string] $Nom) {
    $dest = Join-Path $Modeles $Nom
    if (-not $Force -and (Test-Path $dest)) { Write-Ok "$Nom déjà présent"; return }
    $info = Invoke-RestMethod -Uri "https://huggingface.co/api/models/$Depot" -Headers @{ 'User-Agent' = 'embryon-installer' }
    $fichier = $null
    foreach ($m in $Motifs) {
        $fichier = $info.siblings.rfilename | Where-Object { $_ -like $m } | Select-Object -First 1
        if ($fichier) { break }
    }
    if (-not $fichier) { throw "Aucun fichier $($Motifs -join ' / ') dans $Depot." }
    Write-Etape "Téléchargement de $Depot/$fichier…"
    $part = "$dest.part"
    curl.exe -L --fail --retry 4 --retry-delay 3 -sS -o $part "https://huggingface.co/$Depot/resolve/main/$fichier"
    if ($LASTEXITCODE -ne 0) { throw "Téléchargement de $fichier impossible." }
    Move-Item -Force $part $dest
    Write-Ok "$Nom ($fichier)"
}
Get-FichierHf 'leejet/Z-Image-Turbo-GGUF' @('*Q4_K_M.gguf', '*Q4_K*.gguf', '*Q4_0.gguf') 'z-image-turbo.gguf'
Get-FichierHf 'unsloth/Qwen3-4B-Instruct-2507-GGUF' @('*Q4_K_M.gguf') 'qwen3-4b-instruct.gguf'
Get-FichierHf 'Comfy-Org/z_image_turbo' @('split_files/vae/ae.safetensors', '*vae*.safetensors') 'ae.safetensors'
