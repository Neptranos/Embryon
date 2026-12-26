<#
.SYNOPSIS
    Installe la création d'images et de vidéos d'Embryon : stable-diffusion.cpp (Vulkan) et ses modèles.

.DESCRIPTION
    - sd-cli.exe : dernière version publiée de github.com/leejet/stable-diffusion.cpp (MIT), Vulkan.
    - Modèles (Hugging Face, tous Apache 2.0) :
      images : Z-Image-Turbo + Qwen3-4B-Instruct-2507 + VAE de FLUX (~6 Go) ;
      retouche : FLUX.2 klein 4B + Qwen3-4B + VAE de FLUX.2 (~5 Go) ;
      vidéo : Wan 2.2 TI2V 5B, Wan 2.1 VACE 1.3B, leurs VAE et l'encodeur UMT5-XXL (~9 Go).
    - FFmpeg (winget) : lire les vidéos MP4 que Jérémie veut modifier.
    Relançable sans risque : ce qui est déjà là est gardé.
#>
[CmdletBinding()]
param([switch] $Force, [switch] $SansModeles, [switch] $SansVideo, [switch] $VerifierSeulement)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Outils = Join-Path $EmbryonHome 'outils\stable-diffusion'
$Modeles = Join-Path $EmbryonHome 'modeles\images'
$Videos = Join-Path $EmbryonHome 'modeles\video'
New-Item -ItemType Directory -Force -Path $Outils, $Modeles, $Videos | Out-Null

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
        Assert-Empreinte $zip $asset.digest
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
function Get-FichierHf([string[]] $Depots, [string[]] $Motifs, [string] $Nom, [string] $Dossier = $Modeles) {
    $dest = Join-Path $Dossier $Nom
    if (-not $Force -and -not $VerifierSeulement -and (Test-Path $dest)) { Write-Ok "$Nom déjà présent"; return }
    $fichier = $null; $Depot = $null; $empreinte = $null
    foreach ($d in $Depots) {
        try { $info = Invoke-RestMethod -Uri "https://huggingface.co/api/models/$d`?blobs=true" -Headers @{ 'User-Agent' = 'embryon-installer' } } catch { continue }
        foreach ($m in $Motifs) {
            $fichier = $info.siblings.rfilename | Where-Object { $_ -like $m } | Select-Object -First 1
            if ($fichier) {
                $Depot = $d
                $empreinte = ($info.siblings | Where-Object { $_.rfilename -eq $fichier } | Select-Object -First 1).lfs.sha256
                break
            }
        }
        if ($fichier) { break }
    }
    if (-not $fichier) { throw "Aucun fichier $($Motifs -join ' / ') dans $($Depots -join ', ')." }
    if ($VerifierSeulement) { Write-Ok "$Nom : $Depot/$fichier"; return }
    Write-Etape "Téléchargement de $Depot/$fichier…"
    $part = "$dest.part"
    curl.exe -L --fail --retry 4 --retry-delay 3 -sS -o $part "https://huggingface.co/$Depot/resolve/main/$fichier"
    if ($LASTEXITCODE -ne 0) { throw "Téléchargement de $fichier impossible." }
    Assert-Empreinte $part $empreinte
    Move-Item -Force $part $dest
    Write-Ok "$Nom ($fichier)"
}
Get-FichierHf 'leejet/Z-Image-Turbo-GGUF' @('*Q4_K_M.gguf', '*Q4_K*.gguf', '*Q4_0.gguf') 'z-image-turbo.gguf'
Get-FichierHf 'unsloth/Qwen3-4B-Instruct-2507-GGUF' @('*Q4_K_M.gguf') 'qwen3-4b-instruct.gguf'
Get-FichierHf 'Comfy-Org/z_image_turbo' @('split_files/vae/ae.safetensors', '*vae*.safetensors') 'ae.safetensors'

# Retouche de photos : FLUX.2 klein 4B.
Get-FichierHf 'leejet/FLUX.2-klein-4B-GGUF' @('*Q4_K_M.gguf', '*Q4_K*.gguf', '*Q4_0.gguf') 'flux2-klein-4b.gguf'
Get-FichierHf 'unsloth/Qwen3-4B-GGUF' @('*Q4_K_M.gguf') 'qwen3-4b.gguf'
Get-FichierHf @('Comfy-Org/flux2-klein-4B', 'Comfy-Org/flux2-dev') @('split_files/vae/*.safetensors', '*vae*.safetensors') 'flux2-vae.safetensors'

if ($SansVideo) { return }

# Vidéo : Wan 2.2 TI2V 5B (création) et Wan 2.1 VACE 1.3B (modification).
Get-FichierHf 'QuantStack/Wan2.2-TI2V-5B-GGUF' @('*Q4_K_M.gguf', '*Q4_K*.gguf') 'wan2.2-ti2v-5b.gguf' $Videos
Get-FichierHf 'Comfy-Org/Wan_2.2_ComfyUI_Repackaged' @('split_files/vae/wan2.2_vae.safetensors') 'wan2.2-vae.safetensors' $Videos
Get-FichierHf 'calcuis/wan-1.3b-gguf' @('*vace*q8_0*.gguf', '*vace*.gguf') 'wan2.1-vace-1.3b.gguf' $Videos
Get-FichierHf 'Comfy-Org/Wan_2.1_ComfyUI_repackaged' @('split_files/vae/wan_2.1_vae.safetensors') 'wan2.1-vae.safetensors' $Videos
Get-FichierHf 'city96/umt5-xxl-encoder-gguf' @('*Q4_K_M.gguf', '*Q5_K_M.gguf', '*Q8_0.gguf') 'umt5-xxl-encoder.gguf' $Videos

if ($VerifierSeulement) { return }

# FFmpeg : sd-cli s'en sert pour lire les vidéos MP4 (trouvé dans le PATH).
if ($ModePortable) {
    # Mode portable : FFmpeg (build « essentials » de gyan.dev, celle de winget) dans donnees\outils\ffmpeg.
    $ff = Join-Path $PortableDir 'outils\ffmpeg'
    if (-not (Test-Path (Join-Path $ff 'bin\ffmpeg.exe'))) {
        Write-Etape 'Téléchargement de FFmpeg (portable)…'
        $z = Join-Path $env:TEMP 'ffmpeg.zip'
        Invoke-WebRequest -UseBasicParsing -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $z
        # gyan.dev publie l'empreinte à côté de l'archive.
        $attendue = (Invoke-WebRequest -UseBasicParsing -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256').Content
        if ($attendue -is [byte[]]) { $attendue = [Text.Encoding]::ASCII.GetString($attendue) }
        Assert-Empreinte $z ($attendue.Trim() -split '\s+')[0]
        $x = Join-Path $env:TEMP 'ffmpeg-x'
        Remove-Item -Recurse -Force $x -ErrorAction SilentlyContinue
        Expand-Archive -Path $z -DestinationPath $x -Force
        Move-Item (Get-ChildItem $x -Directory | Select-Object -First 1).FullName $ff
        Remove-Item -Recurse -Force $x, $z
    }
    $env:Path = "$(Join-Path $ff 'bin');$env:Path"
    Write-Ok 'FFmpeg portable'
} elseif (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
    Write-Etape 'Installation de FFmpeg (lecture des vidéos MP4)…'
    winget install --id Gyan.FFmpeg --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity
    Update-Path
}