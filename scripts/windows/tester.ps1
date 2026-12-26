<#
.SYNOPSIS
    Phase 1 : test LoRA en Vulkan sur Gemma 4, puis mesure de vitesse des modèles.

.DESCRIPTION
    1. embryon lora-test : entraîne un petit expert sur Gemma 4 E2B et vérifie qu'il marche.
    2. embryon bench     : mesure Gemma 4 E4B (réflexe) et 26B-A4B (cœur) sur la carte.
    Un résumé est écrit dans %LOCALAPPDATA%\Embryon\resultats\ et copié dans le
    presse-papiers : il suffit de le coller dans la discussion avec Claude.

.PARAMETER Etapes
    lora, essai, voix, bench (par défaut : tous).
#>
[CmdletBinding()]
param([string[]] $Etapes = @('lora', 'essai', 'voix', 'bench'))

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'commun.ps1')
$Etapes = @($Etapes | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim().ToLower() } | Where-Object { $_ })

if (-not (Test-Path $EmbryonExe)) { throw 'embryon.exe introuvable : lance d''abord INSTALLER.cmd.' }

$dossier = Join-Path $EmbryonHome 'resultats'
New-Item -ItemType Directory -Force -Path $dossier | Out-Null
$date = Get-Date -Format 'yyyy-MM-dd_HH-mm-ss'
$resume = Join-Path $dossier "phase1_$date.txt"

Push-Location $RepoRoot
try {
    Start-Transcript -Path $resume | Out-Null
    & $EmbryonExe info
    if ($Etapes -contains 'lora') {
        Write-Titre 'Test LoRA en Vulkan (Gemma 4 E2B)'
        & $EmbryonExe lora-test
        $codeLora = $LASTEXITCODE
        Write-Host "Code de sortie lora-test : $codeLora"
    }
    if ($Etapes -contains 'essai') {
        Write-Titre 'Essai de bout en bout : mémoire, image, agent (réflexe Gemma 4 E4B)'
        & $EmbryonExe essai --reflex
        Write-Host "Code de sortie essai : $LASTEXITCODE"
    }
    if ($Etapes -contains 'voix') {
        Write-Titre 'Voix : réveil, transcription, écho et interruption (sans micro)'
        $voix = Join-Path (Split-Path $EmbryonExe) 'embryon-voix.exe'
        if (Test-Path $voix) {
            & $voix auto-test
            Write-Host "Code de sortie voix : $LASTEXITCODE"
        } else { Write-Host 'embryon-voix.exe absent : lance d''abord VOIX.cmd.' }
    }
    if ($Etapes -contains 'bench') {
        Write-Titre 'Mesure de vitesse'
        & $EmbryonExe bench --which all --prompt 512 --gen 128
        Write-Titre 'Mesure de vitesse, contexte long (32K) sur le cœur'
        & $EmbryonExe bench --which core --prompt 2048 --gen 64 --ctx 32768
    }
} finally {
    Stop-Transcript | Out-Null
    Pop-Location
}

try {
    Get-Content $resume -Raw | Set-Clipboard
    Write-Host ''
    Write-Host "Résumé copié dans le presse-papiers : colle-le dans la discussion avec Claude." -ForegroundColor Green
} catch {
    Write-Host "Résumé : $resume"
}
Write-Host "Fichier : $resume"
