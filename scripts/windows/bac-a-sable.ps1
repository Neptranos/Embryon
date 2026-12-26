<#
.SYNOPSIS
    Installe Python pour le bac à sable d'Embryon : CPython compilé en WebAssembly (WASI).

.DESCRIPTION
    Builds officielles publiées par un développeur du cœur de CPython
    (github.com/brettcannon/cpython-wasi-build, utilisées par la PEP 816).
    Rangé dans %LOCALAPPDATA%\Embryon\outils\python-wasi (python.wasm + lib\).
    Ce Python ne peut rien faire hors du bac à sable : pas de réseau, pas de fichiers du PC.
#>
[CmdletBinding()]
param([switch] $Force)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Dest = Join-Path $EmbryonHome 'outils\python-wasi'
if (-not $Force -and (Test-Path (Join-Path $Dest 'python.wasm'))) { Write-Ok "Python du bac à sable déjà présent ($Dest)"; return }

$rel = Invoke-RestMethod -Uri 'https://api.github.com/repos/brettcannon/cpython-wasi-build/releases/latest' -Headers @{ 'User-Agent' = 'embryon-installer' }
$asset = $rel.assets | Where-Object { $_.name -like 'python-*.zip' } | Select-Object -First 1
if (-not $asset) { $asset = $rel.assets | Where-Object { $_.name -like '*.zip' } | Select-Object -First 1 }
if (-not $asset) { throw "Aucune archive dans la version $($rel.tag_name) de cpython-wasi-build." }
Write-Etape "Téléchargement de $($asset.name) ($($rel.tag_name))…"
$tmp = Join-Path ([IO.Path]::GetTempPath()) "embryon-python-wasi-$PID"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    $zip = Join-Path $tmp $asset.name
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip -UseBasicParsing
    Assert-Empreinte $zip $asset.digest
    Expand-Archive -Path $zip -DestinationPath (Join-Path $tmp 'x') -Force
    $wasm = Get-ChildItem (Join-Path $tmp 'x') -Recurse -Filter 'python.wasm' | Select-Object -First 1
    if (-not $wasm) { throw "python.wasm introuvable dans $($asset.name)." }
    if (Test-Path $Dest) { Remove-Item -Recurse -Force $Dest }
    New-Item -ItemType Directory -Force -Path (Split-Path $Dest) | Out-Null
    Move-Item $wasm.DirectoryName $Dest
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
}
Write-Ok "Python du bac à sable : $Dest ($($rel.tag_name))"
