<#
.SYNOPSIS
    Installe les exercices de programmation de l'évolution autonome d'Embryon (phase 5).

.DESCRIPTION
    Jeux ouverts, avec leurs tests (Embryon juge ses solutions en les exécutant dans
    son bac à sable) :
    - MBPP (Google Research, CC BY 4.0) : 974 problèmes Python ;
    - HumanEval (OpenAI, MIT) : 164 problèmes Python, servent seulement de banc.
    Rangés dans %LOCALAPPDATA%\Embryon\exercices (~0,6 Mo). L'application elle-même ne
    va jamais sur Internet : c'est ce script qui télécharge.
#>
[CmdletBinding()]
param([switch] $Force)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Dest = Join-Path $EmbryonHome 'exercices'
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
$Jeux = @(
    @{ Nom = 'mbpp.jsonl';         Url = 'https://raw.githubusercontent.com/google-research/google-research/master/mbpp/mbpp.jsonl'; Min = 500000 },
    @{ Nom = 'HumanEval.jsonl.gz'; Url = 'https://raw.githubusercontent.com/openai/human-eval/master/data/HumanEval.jsonl.gz';     Min = 40000 }
)
foreach ($j in $Jeux) {
    $f = Join-Path $Dest $j.Nom
    if (-not $Force -and (Test-Path $f) -and ((Get-Item $f).Length -ge $j.Min)) { Write-Ok "$($j.Nom) déjà présent"; continue }
    Write-Etape "Téléchargement de $($j.Nom)…"
    $tmp = "$f.part"
    Invoke-WebRequest -Uri $j.Url -OutFile $tmp -UseBasicParsing
    if ((Get-Item $tmp).Length -lt $j.Min) { Remove-Item -Force $tmp; throw "$($j.Nom) incomplet" }
    Move-Item -Force $tmp $f
}
Write-Ok "Exercices de programmation : $Dest"
