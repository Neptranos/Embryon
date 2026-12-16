<#
.SYNOPSIS
    Installe un langage qu'Embryon a décidé d'apprendre (après l'accord de Jérémie).

.DESCRIPTION
    Lancé par l'application (ou `embryon langage --installer`), avec le plan écrit
    d'après la recette d'Embryon : fichiers à télécharger (https seulement, empreinte
    SHA-256 vérifiée si elle est connue, relevée sinon), archives à extraire dans le
    dossier du langage, exercices libres MultiPL-E (avec leurs tests) à ranger dans le
    dossier des exercices. Ce script est autonome (il n'utilise pas commun.ps1) : il
    est embarqué dans l'application.
#>
[CmdletBinding()]
param([Parameter(Mandatory = $true)] [string] $Plan)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$p = Get-Content -Raw -Encoding UTF8 $Plan | ConvertFrom-Json
$Dossier = [string] $p.dossier
New-Item -ItemType Directory -Force -Path $Dossier | Out-Null
$Utf8 = New-Object System.Text.UTF8Encoding $false

function Get-Fichier([string] $Url, [string] $Sortie) {
    if (-not $Url.StartsWith('https://')) { throw "adresse refusée : $Url" }
    $tmp = "$Sortie.part"
    foreach ($essai in 1..4) {
        try { Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing; break }
        catch { if ($essai -eq 4) { throw }; Start-Sleep -Seconds (5 * $essai) }
    }
    Move-Item -Force $tmp $Sortie
}

$empreintes = New-Object System.Collections.Generic.List[string]
foreach ($t in $p.telechargements) {
    $nom = [string] $t.fichier
    if ($nom -match '[\\/:]' -or $nom.StartsWith('.')) { throw "nom de fichier refusé : $nom" }
    $f = Join-Path $Dossier $nom
    Write-Host "  > Téléchargement de $($t.url)"
    Get-Fichier $t.url $f
    # .NET directement : lancé depuis PowerShell 7, Windows PowerShell 5.1 ne trouve pas
    # toujours Get-FileHash ni Expand-Archive (modules mélangés).
    $flux = [IO.File]::OpenRead($f)
    try { $h = ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($flux)) -replace '-', '').ToLower() }
    finally { $flux.Dispose() }
    if ($t.sha256) {
        if ($h -ne ([string] $t.sha256).ToLower()) { Remove-Item -Force $f; throw "empreinte SHA-256 inattendue pour $nom ($h)" }
        Write-Host "  OK $nom (empreinte vérifiée)"
    } else {
        Write-Host "  OK $nom (SHA-256 $h)"
    }
    $empreintes.Add("$h  $nom")
    switch ([string] $t.extraire) {
        'zip' {
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            $zip = [IO.Compression.ZipFile]::OpenRead($f)
            try {
                foreach ($e in $zip.Entries) {
                    $cible = [IO.Path]::GetFullPath((Join-Path $Dossier $e.FullName))
                    if (-not $cible.StartsWith([IO.Path]::GetFullPath($Dossier))) { throw "chemin refusé dans l'archive : $($e.FullName)" }
                    if ($e.FullName.EndsWith('/')) { New-Item -ItemType Directory -Force -Path $cible | Out-Null; continue }
                    New-Item -ItemType Directory -Force -Path (Split-Path $cible) | Out-Null
                    [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $cible, $true)
                }
            } finally { $zip.Dispose() }
            Remove-Item -Force $f
        }
        { $_ -in 'tar.gz', 'tgz', 'tar.xz' } {
            & tar.exe -xf $f -C $Dossier
            if ($LASTEXITCODE -ne 0) { throw "extraction de $nom impossible" }
            Remove-Item -Force $f
        }
        default { }
    }
}
[IO.File]::WriteAllLines((Join-Path $Dossier 'empreintes.txt'), $empreintes, $Utf8)

# Exercices MultiPL-E (problèmes de HumanEval et MBPP traduits, avec leurs tests).
$Ex = [string] $p.exercices_dir
New-Item -ItemType Directory -Force -Path $Ex | Out-Null
foreach ($cfg in $p.exercices) {
    if ($cfg -notmatch '^(humaneval|mbpp)-[a-z0-9]+$') { throw "jeu refusé : $cfg" }
    Write-Host "  > Exercices MultiPL-E $cfg…"
    $lignes = New-Object System.Collections.Generic.List[string]
    $offset = 0
    do {
        $u = "https://datasets-server.huggingface.co/rows?dataset=nuprl/MultiPL-E&config=$cfg&split=test&offset=$offset&length=100"
        $r = $null
        foreach ($essai in 1..4) {
            try { $r = Invoke-RestMethod -Uri $u -UseBasicParsing; break } catch { Start-Sleep -Seconds (5 * $essai) }
        }
        if (-not $r) { throw "MultiPL-E $cfg : introuvable (ce jeu existe-t-il ?)" }
        foreach ($l in $r.rows) {
            $o = [ordered]@{ name = $l.row.name; prompt = $l.row.prompt; tests = $l.row.tests }
            $lignes.Add(($o | ConvertTo-Json -Compress -Depth 4))
        }
        $offset += 100
    } while ($offset -lt $r.num_rows_total)
    $f = Join-Path $Ex "appris-$($p.id)-$cfg.jsonl"
    [IO.File]::WriteAllLines($f, $lignes, $Utf8)
    Write-Host "  OK MultiPL-E $cfg : $($lignes.Count) problèmes"
}
Write-Host "  OK langage $($p.id) installé dans $Dossier"
