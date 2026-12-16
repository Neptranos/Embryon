<#
.SYNOPSIS
    « Sans censure » (OPTION MANUELLE, désactivée : Jérémie garde la version normale) : télécharge une version décensurée reconnue du cœur (Gemma 4
    26B-A4B, même taille que l'originale, ~13 Go), à comparer ensuite avec
    `embryon sans-censure --candidat <fichier>` (fait par le job GPU).

.DESCRIPTION
    Candidats, dans l'ordre : Heretic (méthode récente qui retire les refus en gardant
    le modèle le plus proche possible de l'original), puis l'« abliteration » de
    huihui-ai ; quantifiés par mradermacher (imatrix). Le projecteur d'images de
    l'original reste valable (la partie vision n'est pas modifiée).
#>
[CmdletBinding()]
param([string] $Quant = 'i1-Q3_K_M')

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Candidats = @(
    @{ Depot = 'mradermacher/gemma-4-26B-A4B-it-uncensored-heretic-i1-GGUF'; Nom = 'gemma-4-26B-A4B-it-heretic' },
    @{ Depot = 'mradermacher/Huihui-gemma-4-26B-A4B-it-abliterated-i1-GGUF'; Nom = 'gemma-4-26B-A4B-it-abliterated' }
)
New-Item -ItemType Directory -Force -Path $ModelsDir | Out-Null
foreach ($c in $Candidats) {
    try {
        $f = Get-ModeleHf -Depot $c.Depot -Fichier "*.$Quant.gguf" -Nom "$($c.Nom)-$Quant.gguf" -Destination $ModelsDir
        Write-Ok "Version décensurée : $f"
        "$($c.Nom)-$Quant.gguf" | Out-File -Encoding ascii (Join-Path $ModelsDir 'coeur-candidat.txt')
        exit 0
    } catch {
        Write-Host "  ! $($c.Depot) : $($_.Exception.Message)" -ForegroundColor DarkYellow
    }
}
throw "aucune version décensurée téléchargeable"
