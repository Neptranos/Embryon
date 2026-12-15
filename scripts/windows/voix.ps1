# Conversation vocale avec Embryon (phase 3).
#   VOIX.cmd                 conversation (cœur Gemma 4 26B-A4B)
#   VOIX.cmd -Reflexe        conversation avec le modèle réflexe (plus rapide)
#   VOIX.cmd -Empreinte      refaire l'empreinte vocale
#   VOIX.cmd -Voix           écouter les 5 voix féminines (fichiers WAV)
#   VOIX.cmd -Test           test complet sans micro
param(
    [switch] $Reflexe,
    [switch] $Empreinte,
    [switch] $Voix,
    [switch] $Test
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'commun.ps1')

$VoixExe = Join-Path $RepoRoot 'target\release\embryon-voix.exe'
if (-not (Test-Path $VoixExe)) {
    Write-Titre 'Compilation d''Embryon (première fois)'
    & (Join-Path $PSScriptRoot 'installer.ps1') -Etapes embryon
    if (-not (Test-Path $VoixExe)) { throw 'embryon-voix.exe introuvable après compilation.' }
}

Write-Titre 'Modèles vocaux'
& $VoixExe installer
if ($LASTEXITCODE -ne 0) { throw 'Téléchargement des modèles vocaux impossible.' }

if ($Test) { & $VoixExe auto-test; exit $LASTEXITCODE }
if ($Voix) {
    $dossier = Join-Path $EmbryonHome 'echantillons-voix'
    & $VoixExe voix --dossier $dossier
    Start-Process explorer.exe $dossier
    exit 0
}
if ($Empreinte) { & $VoixExe enroler; exit $LASTEXITCODE }

Write-Titre 'Conversation vocale'
if ($Reflexe) { & $VoixExe converser --reflex } else { & $VoixExe converser }
