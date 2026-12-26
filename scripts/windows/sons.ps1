<#
.SYNOPSIS
    Installe le modèle de reconnaissance des sons ambiants d'Embryon.

.DESCRIPTION
    CED mini (Apache 2.0, github.com/RicherMans/CED, entraîné sur AudioSet), converti
    pour sherpa-onnx par son équipe (k2-fsa). ~50 Mo à télécharger, ~10 Mo gardés.
    Rangé dans %LOCALAPPDATA%\Embryon\modeles\sons. Tourne hors ligne, sur le processeur.
#>
[CmdletBinding()]
param([switch] $Force)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Nom = 'sherpa-onnx-ced-mini-audio-tagging-2024-04-19'
$Racine = Join-Path $EmbryonHome 'modeles\sons'
$Dest = Join-Path $Racine $Nom
if (-not $Force -and (Test-Path (Join-Path $Dest 'model.int8.onnx'))) { Write-Ok "Reconnaissance des sons déjà présente ($Dest)"; return }

$Url = "https://github.com/k2-fsa/sherpa-onnx/releases/download/audio-tagging-models/$Nom.tar.bz2"
Write-Etape "Téléchargement du modèle des sons ambiants (CED mini)…"
$tmp = Join-Path ([IO.Path]::GetTempPath()) "embryon-sons-$PID"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $arc = Join-Path $tmp "$Nom.tar.bz2"
    Invoke-WebRequest -Uri $Url -OutFile $arc -UseBasicParsing
    Assert-Empreinte $arc 'bec8bfa0af2c20ec3a9e7c6dd6c92d0fb6e96d6b25370ebe7a48e7283a60a02c'
    tar -xjf $arc -C $tmp
    if ($LASTEXITCODE -ne 0) { throw "extraction de $Nom impossible" }
    $src = Join-Path $tmp $Nom
    # Le modèle en pleine précision (39 Mo) ne sert pas : seul l'int8 est chargé.
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $src 'model.onnx')
    if (Test-Path $Dest) { Remove-Item -Recurse -Force $Dest }
    New-Item -ItemType Directory -Force -Path $Racine | Out-Null
    Move-Item $src $Dest
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
}
Write-Ok "Reconnaissance des sons : $Dest"
