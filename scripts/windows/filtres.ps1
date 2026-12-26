<#
.SYNOPSIS
    Télécharge ou rafraîchit les listes de filtres des Shields d'Embryon (bloqueur de pubs et de pisteurs).

.DESCRIPTION
    Les listes sont celles qu'utilise Brave (EasyList, EasyPrivacy, uBlock Origin, listes de Brave).
    Elles vont dans %LOCALAPPDATA%\Embryon\navigateur\filtres ; Embryon les lit au démarrage.
    Sans -Force, rien n'est téléchargé si les listes ont moins de -MaxJours jours.
    Une liste qui ne se télécharge pas garde sa version précédente.
    Doit rester alignée sur LISTES dans crates/embryon-browser/src/shields.rs (vérifié par un test).
#>
[CmdletBinding()]
param(
    [switch] $Force,
    [int] $MaxJours = 3
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Listes = [ordered]@{
    'easylist.txt'       = 'https://raw.githubusercontent.com/easylist/easylist/gh-pages/easylist.txt'
    'easyprivacy.txt'    = 'https://raw.githubusercontent.com/easylist/easylist/gh-pages/easyprivacy.txt'
    'ublock-filters.txt' = 'https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt'
    'ublock-privacy.txt' = 'https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/privacy.txt'
    'ublock-badware.txt' = 'https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/badware.txt'
    'ublock-unbreak.txt' = 'https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/unbreak.txt'
    'brave-specific.txt' = 'https://raw.githubusercontent.com/brave/adblock-lists/master/brave-lists/brave-specific.txt'
    'brave-unbreak.txt'  = 'https://raw.githubusercontent.com/brave/adblock-lists/master/brave-unbreak.txt'
}

$dir = Join-Path $EmbryonHome 'navigateur\filtres'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$limite = (Get-Date).AddDays(-$MaxJours)
$ok = 0; $echecs = 0
foreach ($nom in $Listes.Keys) {
    $dest = Join-Path $dir $nom
    if (-not $Force -and (Test-Path $dest) -and (Get-Item $dest).LastWriteTime -gt $limite) { $ok++; continue }
    $tmp = "$dest.part"
    try {
        # curl réessaie quand le serveur est surchargé (erreur 503), pas Invoke-WebRequest sous PowerShell 5.1.
        & curl.exe -sSL --fail --max-time 60 --retry 5 --retry-delay 5 -o $tmp $Listes[$nom]
        if ($LASTEXITCODE -ne 0) { throw "téléchargement impossible (curl $LASTEXITCODE)" }
        if ((Get-Item $tmp).Length -lt 100) { throw 'fichier vide' }
        Move-Item -Force $tmp $dest
        $ok++
    } catch {
        Remove-Item -Force -ErrorAction SilentlyContinue $tmp
        Write-Host "  ! $nom : $($_.Exception.Message)" -ForegroundColor DarkYellow
        $echecs++
    }
}
Write-Ok "Listes des Shields : $ok à jour, $echecs en échec ($dir)"
