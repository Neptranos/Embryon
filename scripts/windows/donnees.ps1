<#
.SYNOPSIS
    Télécharge un jeu de DONNÉES libre qu'Embryon a décrit dans une recette (après l'accord
    de Jérémie).

.DESCRIPTION
    Lancé par l'application avec le plan tiré de la recette : jeu Hugging Face, sous-ensemble,
    partie et nombre de lignes. Les lignes sont lues par l'API publique des lignes
    (datasets-server.huggingface.co), 100 à la fois, et rangées en JSONL dans le dossier des
    exercices. Aucun programme n'est téléchargé ni lancé. L'empreinte SHA-256 du fichier
    obtenu est relevée à côté (`.sha256`) : le jeu servi par l'API n'en publie pas.
    Ce script est autonome (il n'utilise pas commun.ps1) : il est embarqué dans l'application.
#>
[CmdletBinding()]
param([Parameter(Mandatory = $true)] [string] $Plan)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$p = Get-Content -Raw -Encoding UTF8 $Plan | ConvertFrom-Json
$Sortie = [string] $p.sortie
$Utf8 = New-Object System.Text.UTF8Encoding $false
if ([string] $p.dataset -notmatch '^[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)?$') { throw "jeu refusé : $($p.dataset)" }

$base = 'https://datasets-server.huggingface.co/rows'
$ds = [uri]::EscapeDataString([string] $p.dataset)
$cf = [uri]::EscapeDataString([string] $p.config)
$sp = [uri]::EscapeDataString([string] $p.split)
$max = [int] $p.lignes
$tmp = "$Sortie.part"
$w = New-Object System.IO.StreamWriter($tmp, $false, $Utf8)
$n = 0
try {
    while ($n -lt $max) {
        $long = [Math]::Min(100, $max - $n)
        $url = "$base`?dataset=$ds&config=$cf&split=$sp&offset=$n&length=$long"
        $r = $null
        foreach ($essai in 1..4) {
            try { $r = Invoke-RestMethod -Uri $url -UseBasicParsing; break }
            catch { if ($essai -eq 4) { throw }; Start-Sleep -Seconds (5 * $essai) }
        }
        if (-not $r.rows -or $r.rows.Count -eq 0) { break }
        foreach ($l in $r.rows) { $w.WriteLine(($l | ConvertTo-Json -Depth 20 -Compress)); $n++ }
        if ($r.rows.Count -lt $long) { break }
        Start-Sleep -Milliseconds 500   # politesse envers le site
    }
} finally { $w.Close() }
Move-Item -Force $tmp $Sortie
$h = (Get-FileHash -Algorithm SHA256 $Sortie).Hash.ToLower()
[IO.File]::WriteAllText("$Sortie.sha256", "$h  $(Split-Path -Leaf $Sortie)`n", $Utf8)
Write-Host "  > $n lignes, SHA-256 $h"
