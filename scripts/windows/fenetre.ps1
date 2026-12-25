<#
.SYNOPSIS
    Prépare le lancement de la fenêtre d'Embryon (appelé par EMBRYON.cmd).

.DESCRIPTION
    - Met les DLL de sherpa-onnx (voix) à côté de embryon-fenetre.exe : sinon Windows prend
      l'onnxruntime.dll de System32, plus ancienne et incompatible.
    - Rafraîchit les listes de filtres des Shields si elles ont plus de 3 jours.
    Ne bloque jamais le lancement : un échec est seulement signalé.
#>
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Release = Join-Path $RepoRoot 'target\release'
if (-not (Test-Path (Join-Path $Release 'sherpa-onnx-c-api.dll'))) {
    $src = Get-ChildItem (Join-Path $RepoRoot 'target\sherpa-onnx-prebuilt') -Recurse -Filter 'sherpa-onnx-c-api.dll' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($src) { Copy-Item (Join-Path $src.DirectoryName '*.dll') $Release -Force }
    else { Write-Host "  ! DLL de la voix introuvables : relance INSTALLER.cmd." -ForegroundColor DarkYellow }
}

try { & (Join-Path $PSScriptRoot 'filtres.ps1') } catch { Write-Host "  ! Listes des Shields : $($_.Exception.Message)" -ForegroundColor DarkYellow }
