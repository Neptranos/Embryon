<#
.SYNOPSIS
    Installe la version d'Embryon à partager : programmes déjà compilés, modèles à télécharger.

.DESCRIPTION
    Rien n'est installé dans Windows : tout va dans le dossier « donnees », à côté d'INSTALLER.cmd.
    Le modèle est choisi selon la mémoire de la carte graphique :
      14 Go et plus : Gemma 4 26B-A4B (~13 Go), le cœur habituel d'Embryon ;
      11 à 14 Go    : Gemma 4 E4B en 8 bits (~8 Go) ;
      7 à 11 Go     : Gemma 4 E4B en 4 bits (~5 Go) ;
      moins         : Gemma 4 E4B en 4 bits, sur le processeur (lent).

.PARAMETER Modele
    auto, grand, moyen, petit ou processeur.

.PARAMETER Images
    Ajouter la création d'images (~11 Go) : oui, non ou demander.
#>
[CmdletBinding()]
param(
    [ValidateSet('auto', 'grand', 'moyen', 'petit', 'processeur')] [string] $Modele = 'auto',
    [ValidateSet('oui', 'non', 'demander')] [string] $Images = 'demander'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Racine = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$Donnees = Join-Path $Racine 'donnees'
try { New-Item -ItemType Directory -Force -Path $Donnees | Out-Null }
catch { throw "Impossible d'écrire dans $Racine. Décompresse Embryon dans un dossier à toi (par exemple C:\Embryon), puis relance." }
# Le dossier « donnees » existe : commun.ps1 passe en mode portable.
. (Join-Path $PSScriptRoot 'commun.ps1')

Write-Titre "Installation d'Embryon"
Write-Host "Dossier : $Racine"

# ---------------------------------------------------------------------------
# 1. Le PC
# ---------------------------------------------------------------------------
# Mémoire de la carte : lue dans le registre (Win32_VideoController plafonne à 4 Go).
$Vram = 0
$cle = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
Get-ChildItem $cle -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match '^\d{4}$' } | ForEach-Object {
    $v = (Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue).'HardwareInformation.qwMemorySize'
    if ($v -and [int64]$v -gt $Vram) { $Vram = [int64]$v }
}
$VramGo = [math]::Round($Vram / 1GB, 1)
$RamGo = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
Write-Host "Carte graphique : $VramGo Go de mémoire. Mémoire vive : $RamGo Go."

if ($Modele -eq 'auto') {
    if ($VramGo -ge 14 -and $RamGo -ge 15) { $Modele = 'grand' }
    elseif ($VramGo -ge 11 -and $RamGo -ge 15) { $Modele = 'moyen' }
    elseif ($VramGo -ge 7) { $Modele = 'petit' }
    else { $Modele = 'processeur' }
}
$E4b = 'unsloth/gemma-4-E4B-it-GGUF'
$Choix = switch ($Modele) {
    'grand' { @{ Texte = 'Gemma 4 26B-A4B'; Go = 17; Couches = 999
            Fichiers = @($ModelesConnus['coeur'], $ModelesConnus['vision-coeur']) } }
    'moyen' { @{ Texte = 'Gemma 4 E4B (8 bits)'; Go = 12; Couches = 999
            Fichiers = @($ModelesConnus['reflexe'], $ModelesConnus['vision-reflexe']) } }
    default { @{ Texte = 'Gemma 4 E4B (4 bits)'; Go = 9; Couches = $(if ($Modele -eq 'petit') { 999 } else { 0 })
            Fichiers = @(@{ Depot = $E4b; Fichier = '*E4B-it-Q4_K_M.gguf'; Nom = 'gemma-4-E4B-it-Q4_K_M.gguf' }, $ModelesConnus['vision-reflexe']) } }
}
Write-Ok "Modèle choisi : $($Choix.Texte)"
if ($Modele -eq 'processeur') {
    Write-Host "  ! Pas assez de mémoire sur la carte graphique : Embryon marchera sur le processeur, lentement." -ForegroundColor Yellow
}
$Libre = [math]::Round((New-Object IO.DriveInfo ([IO.Path]::GetPathRoot($Racine))).AvailableFreeSpace / 1GB, 1)
$dejaLa = Test-Path (Join-Path $ModelsDir $Choix.Fichiers[0].Nom)
if (-not $dejaLa -and $Libre -lt $Choix.Go) {
    throw "Il faut environ $($Choix.Go) Go libres sur ce disque ; il en reste $Libre."
}

if ($Images -eq 'demander') {
    $r = Read-Host "Ajouter la création d'images ? 11 Go de plus, carte graphique de 8 Go conseillée (o/N)"
    $Images = if ($r -match '^\s*[oOyY]') { 'oui' } else { 'non' }
}

# ---------------------------------------------------------------------------
# 2. Réglages (gardés s'ils existent déjà)
# ---------------------------------------------------------------------------
$Reglages = Join-Path $Donnees 'embryon.toml'
if (Test-Path $Reglages) { Write-Ok "Réglages gardés : $Reglages" } else {
    $section = "file = `"$($Choix.Fichiers[0].Nom)`"`nmmproj = `"$($Choix.Fichiers[1].Nom)`"`nn_gpu_layers = $($Choix.Couches)`n"
    $texte = "# Réglages d'Embryon, écrits par INSTALLER.cmd.`n`n[core]`n$section`n[reflex]`n$section`n" +
        "# Apprentissage de nuit : demande des outils qui ne sont pas dans cette version.`n[evolution]`nactive = false`n`n" +
        "# L'avatar ne regarde pas l'écran de lui-même ; à allumer dans la fenêtre si tu veux.`n[avatar]`nregarder_ecran = false`n"
    # Sans BOM : le lecteur TOML n'en veut pas.
    [IO.File]::WriteAllText($Reglages, $texte, (New-Object Text.UTF8Encoding $false))
    Write-Ok "Réglages : $Reglages"
}

# ---------------------------------------------------------------------------
# 3. Téléchargements (vérifiés par leur empreinte SHA-256)
# ---------------------------------------------------------------------------
Write-Titre 'Modèles de langage'
New-Item -ItemType Directory -Force -Path $ModelsDir | Out-Null
foreach ($m in @($Choix.Fichiers) + @($ModelesConnus['memoire'])) {
    Get-ModeleHf -Depot $m.Depot -Fichier $m.Fichier -Nom $m.Nom -Destination $ModelsDir | Out-Null
}

Write-Titre 'Voix (~850 Mo)'
& (Join-Path $Racine 'target\release\embryon-voix.exe') installer
if ($LASTEXITCODE -ne 0) { throw 'Téléchargement de la voix impossible : relance INSTALLER.cmd.' }

Write-Titre 'Compléments'
$complements = @('filtres.ps1', 'bac-a-sable.ps1', 'sons.ps1')
foreach ($c in $complements) {
    try { & (Join-Path $PSScriptRoot $c) }
    catch { Write-Host "  ! $c : $($_.Exception.Message) (relance INSTALLER.cmd plus tard)" -ForegroundColor DarkYellow }
}
if ($Images -eq 'oui') {
    try { & (Join-Path $PSScriptRoot 'images.ps1') -SansVideo }
    catch { Write-Host "  ! Création d'images : $($_.Exception.Message) (relance INSTALLER.cmd plus tard)" -ForegroundColor DarkYellow }
}

Write-Titre 'Installation terminée'
Write-Host "Double-clic sur EMBRYON.cmd pour l'ouvrir."
