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
      ajoute la cible wasm32-wasip1 à Rust) ;
    - TACO-verified (MIT) : 12 898 problèmes de programmation compétitive aux solutions
      vérifiées, avec leurs tests d'entrée / sortie ;
    - rStar-Coder (Microsoft, CC BY 4.0), facultatif (-RStar 6000) : problèmes synthétiques
      aux tests validés par vérification croisée. L'API de lecture de Hugging Face ne sert
      pas encore ce jeu (trop gros) : un échec n'arrête pas l'installation.
    -RustSeulement : installe seulement la cible Rust, sans les jeux (un examen n'en a pas besoin).
    HumanEval et MBPP 11-510 servent d'examen final : jamais appris ni utilisés la nuit.
    Rangés dans %LOCALAPPDATA%\Embryon\exercices (~60 Mo). L'application elle-même ne
    va jamais sur Internet : c'est ce script qui télécharge.
#>
[CmdletBinding()]
param([switch] $Force, [int] $RStar = 0, [switch] $RustSeulement)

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
if ($RustSeulement) { $Jeux = @() }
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
foreach ($cfg in @('humaneval-rs', 'mbpp-rs' | Where-Object { -not $RustSeulement })) {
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

# Programmation compétitive, lue page par page par l'API publique de Hugging Face. Seuls
# les champs utiles sont gardés (énoncé, une solution, tests) ; une ligne trop grosse pour
# l'API (champ tronqué) est sautée par Embryon.
function Get-PagesHf([string] $Jeu, [string] $Config, [string] $Split, [int] $Max, [scriptblock] $Garder, [string] $Fichier, [int] $Min) {
    if (-not $Force -and (Test-Path $Fichier) -and ((Get-Item $Fichier).Length -gt $Min)) { Write-Ok "$Jeu déjà présent"; return }
    Write-Etape "Téléchargement de $Jeu ($Config)…"
    # Écrit page par page : TACO-verified dépasse 1 Go et ne doit pas s'accumuler en mémoire.
    $partiel = "$Fichier.part"
    $ecrit = New-Object IO.StreamWriter($partiel, $false, (New-Object System.Text.UTF8Encoding $false))
    $gardees = 0
    $offset = 0
    $total = $Max
    try { do {
        $u = "https://datasets-server.huggingface.co/rows?dataset=$Jeu&config=$Config&split=$Split&offset=$offset&length=100"
        $r = $null
        foreach ($essai in 1..5) {
            try { $r = Invoke-RestMethod -Uri $u -UseBasicParsing; break } catch { Start-Sleep -Seconds (5 * $essai) }
        }
        if (-not $r) { throw "$Jeu : téléchargement impossible (page $offset)" }
        foreach ($l in $r.rows) {
            if ($l.truncated_cells -and $l.truncated_cells.Count -gt 0) { continue }
            $ecrit.WriteLine(((& $Garder $l.row) | ConvertTo-Json -Compress -Depth 6))
            $gardees++
        }
        $total = [math]::Min($Max, [int]$r.num_rows_total)
        $offset += 100
        if ($offset % 2000 -eq 0) { Write-Etape "  $Jeu : $offset / $total" }
    } while ($offset -lt $total) } finally { $ecrit.Dispose() }
    if ($gardees -lt 50) { Remove-Item -Force $partiel; throw "$Jeu incomplet ($gardees problèmes)" }
    Move-Item -Force $partiel $Fichier
    Write-Ok "$Jeu : $gardees problèmes"
}
if (-not $RustSeulement) {
    Get-PagesHf -Jeu 'likaixin/TACO-verified' -Config 'default' -Split 'train' -Max 20000 -Min 1000000 `
        -Fichier (Join-Path $Dest 'taco-verified.jsonl') -Garder {
            param($x)
            [ordered]@{ id = $x.id; question = $x.question; solutions = @($x.solutions | Select-Object -First 1);
                        starter_code = $x.starter_code; input_output = $x.input_output }
        }
}
if ($RStar -gt 0 -and -not $RustSeulement) {
  try {
    Get-PagesHf -Jeu 'microsoft/rStar-Coder' -Config 'synthetic_rl_testcase' -Split 'train' -Max $RStar -Min 500000 `
        -Fichier (Join-Path $Dest 'rstar-coder.jsonl') -Garder {
            param($x)
            [ordered]@{ question_id = $x.question_id; question = $x.question; inputs = $x.inputs; outputs = $x.outputs }
        }
  } catch {
    Write-Host "  ! rStar-Coder indisponible : $($_.Exception.Message)" -ForegroundColor DarkYellow
  }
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
