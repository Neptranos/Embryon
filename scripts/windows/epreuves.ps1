<#
.SYNOPSIS
    Tests exigeants d'Embryon : pièges, journée complète, intelligence, endurance, duel.

.DESCRIPTION
    Sans argument : pièges, journée complète, puis examen. Interrompu (Ctrl+C, coupure), il
    suffit de relancer la même commande : l'examen reprend où il en était.
    Autres essais : EPREUVES.cmd duel A.gguf B.gguf, EPREUVES.cmd endurance --heures 6,
    EPREUVES.cmd examen --rapide. Pour un duel complet, ajouter les lecteurs d'images :
    --images mmprojA.gguf,mmprojB.gguf. Les rapports vont dans mesures\epreuves.
    La fenêtre d'Embryon doit être fermée : la carte ne peut pas tenir deux fois le modèle.
#>
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Demande = @($args)
if ($Demande.Count -eq 0) { $Demande = @('tout') }

if (Get-Process -Name 'embryon-fenetre' -ErrorAction SilentlyContinue) {
    throw 'La fenêtre d''Embryon est ouverte : ferme-la, puis relance.'
}

Write-Titre 'Préparation'
# Un exécutable compilé avant l'arrivée de ces tests ne connaît pas la commande.
$aJour = $false
if (Test-Path $EmbryonExe) {
    $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    & $EmbryonExe epreuves --help 2>&1 | Out-Null
    $aJour = $LASTEXITCODE -eq 0
    $ErrorActionPreference = $eap
}
if (-not $aJour) { & (Join-Path $PSScriptRoot 'installer.ps1') -Etapes embryon }
& (Join-Path $PSScriptRoot 'bac-a-sable.ps1')
# Seules la journée et l'endurance s'exercent la nuit : un examen ou un duel se passe des
# exercices d'entraînement (plus de 1 Go), et la mémoire reste au modèle.
$nuit = @($Demande | Where-Object { $_ -in 'tout', 'journee', 'endurance' }).Count -gt 0
& (Join-Path $PSScriptRoot 'evolution.ps1') -RustSeulement:(-not $nuit)
& (Join-Path $PSScriptRoot 'examen.ps1') -Serveur:(($Demande -contains 'duel') -or ($Demande -contains '--serveur'))

# Rend à Windows la mémoire de la préparation : ce script reste ouvert pendant les tests.
[GC]::Collect()

Write-Titre 'Tests'
$ErrorActionPreference = 'Continue'
& $EmbryonExe epreuves @Demande
$code = $LASTEXITCODE
Write-Host ''
Write-Host "Rapports : $(Join-Path $EmbryonHome 'mesures\epreuves')" -ForegroundColor Cyan
exit $code
