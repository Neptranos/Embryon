<#
.SYNOPSIS
    Installe les questions de l'examen d'Embryon (et, pour un duel, le serveur de llama.cpp).

.DESCRIPTION
    Bancs ouverts et reconnus ; provenance et licences : data\examen\SOURCES.md.
    - CodeContests, Exercism, ClassEval, BBEH, MMLU-ProX, BFCL, MMMU-Pro, BLINK,
      MathVision, DUDE, ChartQAPro, QuALITY, Perception Test : déjà dans le dépôt (data\examen), copiés ;
    - GPQA Diamond (CC BY 4.0) : téléchargé, car ses auteurs demandent de ne pas le publier
      en clair ;
    - reasoning-gym (Apache 2.0) : fabrique des énigmes neuves dans le bac à sable ;
    - llama-server (MIT), seulement avec -Serveur : compare deux modèles à conditions égales.
    Rangés dans exercices\examen et outils\llama-server du dossier d'Embryon. Chaque fichier
    téléchargé a une version figée et une empreinte vérifiée.

    Ces questions servent à mesurer. Elles ne doivent jamais servir à entraîner Embryon.
#>
[CmdletBinding()]
param([switch] $Serveur)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Examen = Join-Path $EmbryonHome 'exercices\examen'
$Roues = Join-Path $Examen 'roues'
New-Item -ItemType Directory -Force -Path $Roues | Out-Null

# Télécharge un fichier et refuse tout contenu différent de celui attendu.
function Get-Verifie([string] $Url, [string] $Sortie, [string] $Sha256) {
    if ((Test-Path $Sortie) -and ((Get-FileHash $Sortie -Algorithm SHA256).Hash -eq $Sha256)) { return }
    $partiel = "$Sortie.part"
    Write-Etape "Téléchargement de $(Split-Path -Leaf $Sortie)…"
    & curl.exe -sSL --fail --retry 5 --retry-delay 5 -o $partiel $Url
    if ($LASTEXITCODE -ne 0) { throw "Téléchargement impossible : $Url" }
    $lu = (Get-FileHash $partiel -Algorithm SHA256).Hash
    if ($lu -ne $Sha256) {
        Remove-Item -Force $partiel
        throw "$(Split-Path -Leaf $Sortie) n'est pas le fichier attendu (empreinte $lu)."
    }
    Move-Item -Force $partiel $Sortie
}

Copy-Item -Force (Join-Path $RepoRoot 'data\examen\*.jsonl.gz') $Examen

$gpqa = Join-Path $Examen 'gpqa_diamond.csv'
if (-not (Test-Path $gpqa)) {
    $tmp = Join-Path $Examen "gpqa-$PID"
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    try {
        $zip = Join-Path $tmp 'gpqa.zip'
        Get-Verifie 'https://raw.githubusercontent.com/idavidrein/gpqa/56686c06f5e19865c153de0fdb11be3890014df7/dataset.zip' $zip '461ae7329f15a3e35f8184d2dac24b990f34fdf12f366ca4062d8e6638cd08dc'
        # Mot de passe public, donné par les auteurs : il empêche seulement la copie automatique.
        # tar.exe (livré avec Windows) sait lire une archive chiffrée, pas Expand-Archive.
        & "$env:SystemRoot\System32\tar.exe" -xf $zip -C $tmp --passphrase 'deserted-untie-orchid' 'dataset/gpqa_diamond.csv'
        if ($LASTEXITCODE -ne 0) { throw 'GPQA : archive illisible' }
        Move-Item -Force (Join-Path $tmp 'dataset\gpqa_diamond.csv') $gpqa
    } catch {
        # Une famille en moins : le rapport le dira, le reste de l'examen garde sa valeur.
        Write-Host "  ! GPQA non installé : $($_.Exception.Message)" -ForegroundColor DarkYellow
    } finally {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
    }
}

$pypi = 'https://files.pythonhosted.org/packages'
Get-Verifie "$pypi/42/21/bb9f6d2f76424f8b516fe83f8026e52e466b0202341bb4ee7a9861e06277/reasoning_gym-0.1.25-py3-none-any.whl" (Join-Path $Roues 'reasoning_gym-0.1.25-py3-none-any.whl') '7f17a3eddb13c015d7d4a755ed576a061df889faf9468bcc2cca334ebe9e0435'
Get-Verifie "$pypi/a2/09/77d55d46fd61b4a135c444fc97158ef34a095e5681d0a6c10b75bf356191/sympy-1.14.0-py3-none-any.whl" (Join-Path $Roues 'sympy-1.14.0-py3-none-any.whl') 'e091cc3e99d2141a0ba2847328f5479b05d94a6635cb96148ccb3f34671bd8f5'
Get-Verifie "$pypi/43/e3/7d92a15f894aa0c9c4b49b8ee9ac9850d6e63b03c9c32c0367a13ae62209/mpmath-1.3.0-py3-none-any.whl" (Join-Path $Roues 'mpmath-1.3.0-py3-none-any.whl') 'a0b2b9fe80bbcd81a6647ff13108738cfb482d481d826cc0e02f5b35e5c88d2c'
Write-Ok "Questions de l'examen : $Examen"

if ($Serveur) {
    $version = 'b13714'
    $dest = Join-Path $EmbryonHome 'outils\llama-server'
    $temoin = Join-Path $dest 'version.txt'
    if (-not ((Test-Path $temoin) -and ((Get-Content -Raw $temoin).Trim() -eq $version))) {
        $zip = Join-Path $EmbryonHome "outils\llama-$version.zip"
        New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
        Get-Verifie "https://github.com/ggml-org/llama.cpp/releases/download/$version/llama-$version-bin-win-vulkan-x64.zip" $zip '30a96b8e4fdcbe33ad5b5b9fb23be2562c5d8f5371afb90e4247ec4ebe0d58e1'
        if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
        Expand-Archive -Path $zip -DestinationPath $dest -Force
        Remove-Item -Force $zip
        Set-Content -Path $temoin -Value $version -Encoding ASCII
    }
    Write-Ok "llama-server $version : $dest"
}
