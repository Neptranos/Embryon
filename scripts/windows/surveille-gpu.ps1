<#
.SYNOPSIS
    Surveille la carte graphique pendant un job du runner GPU (lancé par la garde de
    runner-gpu.ps1, jamais à la main).

.DESCRIPTION
    Arrête le job si :
    - un programme Embryon qui n'appartient pas au job est ouvert (Jérémie veut s'en servir) ;
    - la carte est presque pleine (une carte saturée fait tomber le pilote AMD) ;
    - un autre programme, un jeu par exemple, prend beaucoup de mémoire sur la carte ;
    - la mémoire de la carte ou la liste des programmes devient illisible.

    Seuls les programmes lancés par le job sont arrêtés : ceux qui descendent du processus
    « Runner.Worker » de ce job. Embryon et les autres programmes de Jérémie ne sont jamais touchés.
#>
[CmdletBinding()]
param(
    # Numéro du processus Runner.Worker de ce job.
    [Parameter(Mandatory)] [int] $Worker,
    # Dossier du journal et des témoins.
    [Parameter(Mandatory)] [string] $Dossier,
    # Carte entière (Mo) : au-delà, arrêt immédiat.
    [int] $LimiteCarte = 15700,
    # Mémoire prise par les programmes hors du job (Mo) : au-delà, 3 relevés de suite, arrêt.
    [int] $LimiteAutres = 3500,
    [string] $Embryon = 'embryon*',
    # Essai : écrit ce qui serait arrêté, sans rien arrêter.
    [switch] $Simulation
)

$ErrorActionPreference = 'Stop'
$journal = Join-Path $Dossier 'surveillance.log'
$temoin = Join-Path $Dossier 'surveillance-active.txt'
$raison = Join-Path $Dossier 'surveillance-raison.txt'

function Write-Journal([string] $texte) {
    "{0:yyyy-MM-dd HH:mm:ss} {1}" -f (Get-Date), $texte | Add-Content -Path $journal -Encoding UTF8
}

# ---------------------------------------------------------------------------
#  PROGRAMMES DU JOB
#  Un numéro de processus peut être réutilisé par Windows : chaque programme est
#  reconnu par son numéro ET son heure de création, et un enfant est toujours plus
#  jeune que son parent.
# ---------------------------------------------------------------------------
$connus = @{}      # programmes du job : numéro -> heure de création
$script:racine = $null

function Update-Job($tous) {
    $parNumero = @{}
    foreach ($p in $tous) { $parNumero[[int]$p.ProcessId] = $p }
    $w = $parNumero[$Worker]
    if (-not $w) { return $false }
    if ($null -eq $script:racine) { $script:racine = $w.CreationDate }
    if ($w.CreationDate -ne $script:racine) { return $false }

    # Parents possibles : le Worker, et les programmes du job vus au relevé précédent. Un numéro
    # repris par un autre programme est retiré.
    $parents = @{ $Worker = $script:racine }
    foreach ($n in @($connus.Keys)) {
        $actuel = $parNumero[$n]
        if ($actuel -and $actuel.CreationDate -ne $connus[$n]) { $connus.Remove($n) }
        else { $parents[$n] = $connus[$n] }
    }
    do {
        $ajout = $false
        foreach ($p in $tous) {
            $n = [int]$p.ProcessId; $pere = [int]$p.ParentProcessId
            if ($n -eq $Worker -or $connus.ContainsKey($n) -or -not $parents.ContainsKey($pere)) { continue }
            if ($p.CreationDate -lt $parents[$pere]) { continue }
            # La garde, cette surveillance et le compte rendu de fin (et leurs enfants) sont laissés.
            # conhost aussi : le fermer couperait la console du runner lui-même.
            if ($n -eq $PID -or $p.Name -eq 'conhost.exe' -or $p.CommandLine -match 'garde-embryon\.ps1|surveille-gpu\.ps1|fin-embryon\.ps1') { continue }
            $connus[$n] = $p.CreationDate; $parents[$n] = $p.CreationDate; $ajout = $true
        }
    } while ($ajout)
    # Les programmes terminés sont oubliés : leur numéro peut resservir.
    foreach ($n in @($connus.Keys)) { if (-not $parNumero.ContainsKey($n)) { $connus.Remove($n) } }
    return $true
}

function Stop-ProgrammesDuJob {
    foreach ($n in @($connus.Keys)) {
        try {
            $p = Get-Process -Id $n -ErrorAction Stop
            # Dernière vérification juste avant l'arrêt : toujours le même programme ?
            if ([Math]::Abs(($p.StartTime - $connus[$n]).TotalMilliseconds) -gt 50) { continue }
            if ($Simulation) { Write-Journal "SIMULATION : arrêterait $($p.ProcessName) ($n)"; continue }
            $p.Kill()
            Write-Journal "arrêté : $($p.ProcessName) ($n)"
        } catch { continue }   # déjà terminé
    }
}

# ---------------------------------------------------------------------------
#  RELEVÉS, UNE FOIS PAR SECONDE, JUSQU'À LA FIN DU JOB
# ---------------------------------------------------------------------------
Remove-Item $raison -ErrorAction SilentlyContinue
$motif = $null; $autresHaut = 0; $illisible = 0
Write-Journal "début, job $Worker"
while ($true) {
    try {
        $tous = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CreationDate, CommandLine, Name)
        if (-not (Update-Job $tous)) { break }
        if (-not $motif) {
            $carte = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory |
                Sort-Object DedicatedUsage -Descending | Select-Object -First 1
            if ($null -eq $carte) { throw 'mémoire de la carte illisible' }
            $total = [int]($carte.DedicatedUsage / 1MB)
            $duJob = 0
            foreach ($g in @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory)) {
                if ($g.Name -match '^pid_(\d+)_' -and $connus.ContainsKey([int]$Matches[1])) { $duJob += $g.DedicatedUsage / 1MB }
            }
            $autres = [int]($total - $duJob)
            if ($autres -gt $LimiteAutres) { $autresHaut++ } else { $autresHaut = 0 }
            $ouvert = @($tous | Where-Object { $_.Name -like $Embryon -and -not $connus.ContainsKey([int]$_.ProcessId) })

            if ($ouvert.Count -gt 0) { $motif = "$($ouvert[0].Name) a été ouvert sur le PC" }
            elseif ($total -gt $LimiteCarte) { $motif = "carte presque pleine ($total Mo, limite $LimiteCarte Mo)" }
            elseif ($autresHaut -ge 3) { $motif = "d'autres programmes utilisent la carte ($autres Mo, limite $LimiteAutres Mo)" }
        }
        $illisible = 0
        if (-not (Test-Path $temoin)) { "$PID" | Set-Content $temoin }
    } catch {
        $illisible++
        Write-Journal "relevé impossible : $_"
        if ($illisible -ge 5 -and -not $motif) { $motif = 'relevés impossibles, essai trop risqué' }
    }
    if ($motif) {
        if (-not (Test-Path $raison)) { $motif | Set-Content $raison -Encoding UTF8; Write-Journal "ARRÊT DU JOB : $motif" }
        # Répété jusqu'à la fin : les étapes « always() » suivantes sont arrêtées aussi.
        Stop-ProgrammesDuJob
        if ($Simulation) { break }
    }
    Start-Sleep -Milliseconds 1000
}
Remove-Item $temoin -ErrorAction SilentlyContinue
Write-Journal 'fin'
