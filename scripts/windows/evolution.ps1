<#
.SYNOPSIS
    Installe les exercices de programmation de l'évolution autonome d'Embryon (phase 5).

.DESCRIPTION
    Jeux ouverts, avec leurs tests (Embryon juge ses solutions en les exécutant dans
    son bac à sable) :
    - MBPP (Google Research, CC BY 4.0) : 974 problèmes Python ;
    - HumanEval (OpenAI, MIT) : 164 problèmes Python, servent seulement de banc ;
    - CRUXEval (Meta, MIT) : 800 fonctions à lire (« que renvoie f(x) ? ») ;
    - MultiPL-E (Northeastern University) : les mêmes problèmes traduits en Rust, avec
      leurs tests (le Rust est compilé en WebAssembly et exécuté dans le bac à sable :
      ajoute la cible wasm32-wasip1 à Rust).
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
    @{ Nom = 'HumanEval.jsonl.gz'; Url = 'https://raw.githubusercontent.com/openai/human-eval/master/data/HumanEval.jsonl.gz';     Min = 40000 },
    @{ Nom = 'cruxeval.jsonl';     Url = 'https://raw.githubusercontent.com/facebookresearch/cruxeval/main/data/cruxeval.jsonl';   Min = 150000 }
)
foreach ($j in $Jeux) {
    $f = Join-Path $Dest $j.Nom
    if (-not $Force -and (Test-Path $f) -and ((Get-Item $f).Length -ge $j.Min)) { Write-Ok "$($j.Nom) déjà présent"; continue }
    Write-Etape "Téléchargement de $($j.Nom)…"
    $tmp = "$f.part"
    # curl réessaie quand le serveur est surchargé (erreur 503), pas Invoke-WebRequest sous PowerShell 5.1.
    & curl.exe -sSL --fail --retry 5 --retry-delay 5 -o $tmp $j.Url
    if ($LASTEXITCODE -ne 0) { throw "$($j.Nom) : téléchargement impossible" }
    if ((Get-Item $tmp).Length -lt $j.Min) { Remove-Item -Force $tmp; throw "$($j.Nom) incomplet" }
    Move-Item -Force $tmp $f
}
# MultiPL-E (Rust), lu ligne par ligne par l'API publique de Hugging Face.
foreach ($cfg in 'humaneval-rs', 'mbpp-rs') {
    $f = Join-Path $Dest "multipl-e-$cfg.jsonl"
    if (-not $Force -and (Test-Path $f) -and ((Get-Item $f).Length -gt 50000)) { Write-Ok "MultiPL-E $cfg déjà présent"; continue }
    Write-Etape "Téléchargement de MultiPL-E $cfg…"
    $lignes = New-Object System.Collections.Generic.List[string]
    $offset = 0
    do {
        $u = "https://datasets-server.huggingface.co/rows?dataset=nuprl/MultiPL-E&config=$cfg&split=test&offset=$offset&length=100"
        $r = $null
        foreach ($essai in 1..4) {
            try { $r = Invoke-RestMethod -Uri $u -UseBasicParsing; break } catch { Start-Sleep -Seconds (5 * $essai) }
        }
        if (-not $r) { throw "MultiPL-E $cfg : téléchargement impossible" }
        foreach ($l in $r.rows) {
            $o = [ordered]@{ name = $l.row.name; prompt = $l.row.prompt; tests = $l.row.tests }
            $lignes.Add(($o | ConvertTo-Json -Compress -Depth 4))
        }
        $offset += 100
    } while ($offset -lt $r.num_rows_total)
    if ($lignes.Count -lt 100) { throw "MultiPL-E $cfg incomplet ($($lignes.Count) problèmes)" }
    [IO.File]::WriteAllLines($f, $lignes, (New-Object System.Text.UTF8Encoding $false))
    Write-Ok "MultiPL-E $cfg : $($lignes.Count) problèmes"
}

# Rust → WebAssembly pour le bac à sable.
$rustup = @('rustup', "$env:USERPROFILE\.cargo\bin\rustup.exe") | Where-Object { Get-Command $_ -ErrorAction SilentlyContinue } | Select-Object -First 1
if ($rustup) {
    # rustup écrit sa progression sur stderr : avec « Stop », Windows PowerShell 5.1 en ferait une erreur.
    $eap = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    & $rustup target add wasm32-wasip1 2>&1 | Out-Null
    $ErrorActionPreference = $eap
    if ($LASTEXITCODE -eq 0) { Write-Ok 'Rust : cible wasm32-wasip1 (exercices Rust dans le bac à sable)' }
    else { Write-Host '  ! Rust : cible wasm32-wasip1 non installée (exercices Rust désactivés)' -ForegroundColor DarkYellow }
} else {
    Write-Host '  ! rustup introuvable : exercices Rust désactivés' -ForegroundColor DarkYellow
}
Write-Ok "Exercices de programmation : $Dest"
