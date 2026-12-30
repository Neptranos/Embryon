<#
.SYNOPSIS
    Fait de ce PC un « runner » GitHub Actions pour le dépôt Embryon : les tests
    sur la vraie carte graphique (RX 6900 XT) se lancent alors tout seuls à chaque
    modification, sans action de ta part.

.DESCRIPTION
    1. installe GitHub CLI (winget) et te connecte à GitHub (une page s'ouvre : clique « Authorize ») ;
    2. télécharge le runner officiel GitHub Actions dans C:\actions-runner-embryon ;
    3. l'enregistre pour CE dépôt uniquement, avec l'étiquette « gpu-6900xt » ;
    4. le lance tout de suite, puis à chaque ouverture de ta session Windows (tâche planifiée,
       sous ton compte : il a accès à la carte graphique et aux modèles déjà téléchargés).

    Les tests GPU n'utilisent que le dossier du runner et %LOCALAPPDATA%\Embryon-ci ;
    ils réutilisent tes modèles (%LOCALAPPDATA%\Embryon\modeles) sans les modifier.
    Pour tout retirer : RUNNER-GPU.cmd -Desinstaller

.PARAMETER Desinstaller
    Arrête et supprime le runner (et le désenregistre de GitHub).
#>
[CmdletBinding()]
param(
    [switch] $Desinstaller,
    [string] $Depot = 'Neptranos/Embryon'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
. (Join-Path $PSScriptRoot 'commun.ps1')

$Dossier = 'C:\actions-runner-embryon'
if ($ModePortable) {
    # Mode portable : le runner, GitHub CLI et les données de test restent dans « donnees ».
    $Dossier = Join-Path $PortableDir 'runner'
    $env:GH_CONFIG_DIR = Join-Path $PortableDir 'outils\gh-config'
}
$Tache = 'Embryon - runner GitHub (GPU)'
$Nom = "$env:COMPUTERNAME-6900xt"

function Assert-Gh {
    if ($ModePortable) {
        # GitHub CLI portable (archive officielle) dans donnees\outils\gh.
        $gh = Join-Path $PortableDir 'outils\gh'
        if (-not (Test-Path (Join-Path $gh 'bin\gh.exe'))) {
            Write-Etape 'Téléchargement de GitHub CLI (portable)…'
            $rel = Invoke-RestMethod 'https://api.github.com/repos/cli/cli/releases/latest'
            $asset = $rel.assets | Where-Object { $_.name -like 'gh_*_windows_amd64.zip' } | Select-Object -First 1
            $zip = Join-Path $env:TEMP $asset.name
            Invoke-WebRequest -UseBasicParsing -Uri $asset.browser_download_url -OutFile $zip
            Assert-Empreinte $zip $asset.digest
            Expand-Archive -Path $zip -DestinationPath $gh -Force
            Remove-Item $zip
        }
        $env:Path = "$(Join-Path $gh 'bin');$env:Path"
    }
    if (-not (Test-Commande gh)) {
        Write-Etape 'Installation de GitHub CLI…'
        winget install --id GitHub.cli --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity
        Update-Path
        if (-not (Test-Commande gh)) { throw 'GitHub CLI introuvable après installation : ferme et rouvre la fenêtre, puis relance.' }
    }
    gh auth status 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0) {
        Write-Etape 'Connexion à GitHub : une page va s''ouvrir, valide avec le code affiché.'
        gh auth login --hostname github.com --git-protocol https --web --scopes repo
        if ($LASTEXITCODE -ne 0) { throw 'Connexion à GitHub annulée.' }
    }
}

function Get-Jeton([string] $sorte) {
    $j = gh api -X POST "repos/$Depot/actions/runners/$sorte-token" --jq .token
    if ($LASTEXITCODE -ne 0 -or -not $j) { throw "Impossible d'obtenir le jeton GitHub ($sorte). Es-tu bien propriétaire du dépôt $Depot ?" }
    return $j
}

if ($Desinstaller) {
    Write-Titre 'Retrait du runner GPU'
    Unregister-ScheduledTask -TaskName $Tache -Confirm:$false -ErrorAction SilentlyContinue
    Get-Process -Name 'Runner.Listener', 'Runner.Worker' -ErrorAction SilentlyContinue | Stop-Process -Force
    if (Test-Path (Join-Path $Dossier 'config.cmd')) {
        Assert-Gh
        $jeton = Get-Jeton 'remove'
        & (Join-Path $Dossier 'config.cmd') remove --token $jeton
    }
    Remove-Item -Recurse -Force $Dossier -ErrorAction SilentlyContinue
    gh variable delete GPU_RUNNER --repo $Depot 2>$null | Out-Null
    Write-Ok 'Runner retiré.'
    return
}

Write-Titre 'Runner GitHub Actions pour les tests GPU'
Assert-Gh

if (-not (Test-Path (Join-Path $Dossier 'config.cmd'))) {
    Write-Etape 'Téléchargement du runner officiel GitHub Actions…'
    $rel = gh api repos/actions/runner/releases/latest | ConvertFrom-Json
    $asset = $rel.assets | Where-Object { $_.name -like 'actions-runner-win-x64-*.zip' } | Select-Object -First 1
    if (-not $asset) { throw 'Archive du runner introuvable.' }
    New-Item -ItemType Directory -Force -Path $Dossier | Out-Null
    $zip = Join-Path $env:TEMP $asset.name
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zip -UseBasicParsing
    Assert-Empreinte $zip $asset.digest
    Expand-Archive -Path $zip -DestinationPath $Dossier -Force
    Remove-Item $zip
    Write-Ok "Runner $($rel.tag_name) dans $Dossier"
}

if (-not (Test-Path (Join-Path $Dossier '.runner'))) {
    Write-Etape "Enregistrement auprès de $Depot (étiquette gpu-6900xt)…"
    $jeton = Get-Jeton 'registration'
    & (Join-Path $Dossier 'config.cmd') --unattended --url "https://github.com/$Depot" --token $jeton `
        --name $Nom --labels 'gpu-6900xt' --work '_work' --replace
    if ($LASTEXITCODE -ne 0) { throw 'Enregistrement du runner refusé.' }
    Write-Ok "Runner « $Nom » enregistré"
} else {
    Write-Ok 'Runner déjà enregistré'
}

# --- Verrous de sécurité (dépôt public) -------------------------------------------------
# 1) Garde locale : avant chaque job, le runner exécute ce script ; il refuse tout ce qui
#    n'est pas un envoi (push) ou un lancement manuel, par le propriétaire, sur ce dépôt.
#    Une PR venant d'un fork ne peut donc jamais exécuter de code sur ce PC, même si elle
#    modifie les workflows.
$Proprietaire = $Depot.Split('/')[0]
# Mémoire de la carte déjà prise (Mo) au-delà de laquelle un essai est refusé. Le bureau prend 1,5 à
# 1,8 Go et le cœur en 32K environ 13,6 Go sur 16 : ajustable si des jobs sont refusés à tort.
$OccupationMaxMo = 2300
$garde = Join-Path $Dossier 'garde-embryon.ps1'
@"
`$ok = (`$env:GITHUB_REPOSITORY -eq '$Depot') -and
       (@('push', 'workflow_dispatch') -contains `$env:GITHUB_EVENT_NAME) -and
       (`$env:GITHUB_ACTOR -eq '$Proprietaire') -and
       (`$env:GITHUB_TRIGGERING_ACTOR -eq '$Proprietaire')
if (-not `$ok) {
    Write-Host "Job refusé par la garde d'Embryon : dépôt=`$env:GITHUB_REPOSITORY, événement=`$env:GITHUB_EVENT_NAME, auteur=`$env:GITHUB_ACTOR / `$env:GITHUB_TRIGGERING_ACTOR"
    exit 1
}
# La carte de Jérémie d'abord : pas d'essai si Embryon est ouvert ou si la carte est déjà
# occupée. Une carte saturée fait tomber le pilote AMD (arrivé le 25/12).
`$ouverts = @(Get-Process -Name 'embryon*' -ErrorAction SilentlyContinue)
if (`$ouverts.Count -gt 0) {
    Write-Host "Job refusé par la garde d'Embryon : `$((`$ouverts.Name | Sort-Object -Unique) -join ', ') est ouvert sur le PC. Relance le job une fois Embryon fermé."
    exit 1
}
try {
    `$carte = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory -ErrorAction Stop |
        Sort-Object DedicatedUsage -Descending | Select-Object -First 1
} catch { `$carte = `$null }
if (`$null -eq `$carte) {
    Write-Host "Job refusé par la garde d'Embryon : mémoire de la carte illisible, essai trop risqué."
    exit 1
}
`$occupe = [int](`$carte.DedicatedUsage / 1MB)
if (`$occupe -gt $OccupationMaxMo) {
    Write-Host "Job refusé par la garde d'Embryon : carte déjà occupée (`$occupe Mo, limite $OccupationMaxMo Mo). Ferme les jeux ou programmes qui l'utilisent, puis relance le job."
    exit 1
}
# Surveillance pendant tout le job (surveille-gpu.ps1). Sans elle, pas d'essai.
`$n = `$PID; `$worker = `$null
while (`$n -and -not `$worker) {
    `$p = Get-CimInstance Win32_Process -Filter "ProcessId=`$n"
    if (`$p.Name -eq 'Runner.Worker.exe') { `$worker = `$n } elseif (`$p) { `$n = [int]`$p.ParentProcessId } else { `$n = 0 }
}
Remove-Item '$Dossier\surveillance-active.txt', '$Dossier\surveillance-raison.txt' -ErrorAction SilentlyContinue
if (`$worker) {
    Start-Process powershell -WindowStyle Hidden -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File ```"$Dossier\surveille-gpu.ps1```" -Worker `$worker -Dossier ```"$Dossier```""
    foreach (`$i in 1..30) { if (Test-Path '$Dossier\surveillance-active.txt') { break }; Start-Sleep -Milliseconds 500 }
}
if (-not (Test-Path '$Dossier\surveillance-active.txt')) {
    Write-Host "Job refusé par la garde d'Embryon : la surveillance de la carte n'a pas démarré."
    exit 1
}
Write-Host "Garde d'Embryon : job autorisé (`$env:GITHUB_EVENT_NAME par `$env:GITHUB_ACTOR)."
"@ | Set-Content -Path $garde -Encoding UTF8
Copy-Item (Join-Path $PSScriptRoot 'surveille-gpu.ps1') $Dossier -Force
# Compte rendu à la fin du job : dit pourquoi la surveillance l'a arrêté, le cas échéant.
$finJob = Join-Path $Dossier 'fin-embryon.ps1'
@"
if (Test-Path '$Dossier\surveillance-raison.txt') {
    Write-Host "Job arrêté par la surveillance d'Embryon : `$(Get-Content '$Dossier\surveillance-raison.txt' -Raw -Encoding UTF8)"
}
exit 0
"@ | Set-Content -Path $finJob -Encoding UTF8
$envRunner = @("ACTIONS_RUNNER_HOOK_JOB_STARTED=$garde", "ACTIONS_RUNNER_HOOK_JOB_COMPLETED=$finJob")
# Mode portable : les jobs réutilisent les outils et modèles de « donnees » (voir portable.ps1).
if ($ModePortable) { $envRunner += "EMBRYON_PORTABLE=$PortableDir" }
$envRunner | Set-Content -Path (Join-Path $Dossier '.env') -Encoding ASCII
Write-Ok 'Garde locale installée (seuls tes envois lancent un job, et jamais si Embryon est ouvert ou la carte occupée)'

# 2) Réglages GitHub du dépôt : approbation obligatoire des workflows de contributeurs
#    extérieurs, et jeton des workflows en lecture seule par défaut.
gh api -X PUT "repos/$Depot/actions/permissions/fork-pr-contributor-approval" -f approval_policy=all_external_contributors 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { Write-Ok 'Workflows des contributeurs extérieurs : approbation obligatoire' }
else { Write-Host '  ! Règle à cocher à la main : Settings > Actions > General > « Require approval for all external contributors »' -ForegroundColor Yellow }
gh api -X PUT "repos/$Depot/actions/permissions/workflow" -f default_workflow_permissions=read -F can_approve_pull_request_reviews=false 2>$null | Out-Null
if ($LASTEXITCODE -eq 0) { Write-Ok 'Jeton des workflows : lecture seule par défaut' }
else { Write-Host '  ! Règle à cocher à la main : Settings > Actions > General > Workflow permissions > « Read repository contents »' -ForegroundColor Yellow }

# Démarrage à l'ouverture de session, sous ton compte (accès au GPU), fenêtre cachée.
$action = New-ScheduledTaskAction -Execute 'cmd.exe' -Argument "/c `"$Dossier\run.cmd`"" -WorkingDirectory $Dossier
$declencheur = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$reglages = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) -Hidden
Register-ScheduledTask -TaskName $Tache -Action $action -Trigger $declencheur -Settings $reglages `
    -Description 'Exécute les tests GPU d''Embryon envoyés par GitHub Actions.' -Force | Out-Null
Start-ScheduledTask -TaskName $Tache
Write-Ok 'Runner démarré ; il redémarrera à chaque ouverture de session.'

# Active le job GPU dans la CI (variable du dépôt lue par .github/workflows/ci.yml).
gh variable set GPU_RUNNER --repo $Depot --body 1 | Out-Null
if ($LASTEXITCODE -eq 0) { Write-Ok 'Tests GPU activés dans GitHub Actions' }

Write-Titre 'Terminé'
Write-Host 'Les tests GPU tourneront automatiquement quand ce PC est allumé et ta session ouverte.'
Write-Host "Pour le retirer : RUNNER-GPU.cmd -Desinstaller"
