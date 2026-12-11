# Jobmind : le Jobmind.zip d'une publication (outils\publier.ps1). Repris de Mindcare. Il n'est jamais construit sur ce
# PC : il vient de la construction GitHub de CE commit (.github\workflows\release.yml, job « Construire Jobmind »), et
# n'est accepté que si son attestation GitHub dit qu'il a été construit par ce dépôt, par release.yml, à partir de ce
# commit (vérifier seulement qu'une attestation existe ne suffit pas). Sinon : erreur, et la publication est annulée
# avant toute signature. Sans ça, la signature de Jordan couvrirait un fichier qu'on aurait pu remplacer en route.
# Avant, les tests de GitHub de ce commit (.github\workflows\tests.yml : tests Rust, contrat de la suite avec le vrai
# Mindset, cargo deny...) doivent avoir réussi, en suite complète (job « Rust (suite complète) ») : si la dernière
# exécution était ciblée, ce script lance la suite complète (gh workflow run tests.yml -f complet=true) et l'attend. GitHub les lance à chaque envoi ; si une minute après aucune exécution
# n'existe pour ce commit (tests.yml sans « push », comme quand le dépôt était privé), ce script les lance, une seule fois.
#
#   & '.\outils\zip-rust-github.ps1'             le chemin du Jobmind.zip vérifié ; si GitHub ne l'a pas encore construit
#                                                pour ce commit, la construction est lancée (le commit doit déjà être
#                                                envoyé), puis attendue (40 minutes au plus), comme les tests
#   & '.\outils\zip-rust-github.ps1' -Essai      rien n'est lancé : seulement une construction déjà faite pour ce
#                                                commit ; s'il n'y en a pas, rien ($null)
#   -SansTest                                    n'attend pas les tests de GitHub (urgence seulement)
param([switch]$Essai, [switch]$SansTest)
$ErrorActionPreference = 'Stop'
$Depot = 'JordanJacquot/Jobmind'
$Workflow = '.github/workflows/release.yml'
$Artefact = 'Jobmind-rust'
$racine = Split-Path $PSScriptRoot -Parent

# gh et git : seul leur code de sortie compte (leurs messages normaux passent par la sortie d'erreur)
function Invoke-Outil([string]$Exe, [string[]]$Arguments) {
    $ErrorActionPreference = 'Continue'
    # (12/12 : gh répond en UTF-8 ; lu avec l'encodage d'une console Windows classique (850), « suite complète »
    # devenait « suite compl├¿te » et la publication attendait 40 minutes un job qu'elle ne reconnaissait pas)
    $avant = [Console]::OutputEncoding
    try { [Console]::OutputEncoding = New-Object Text.UTF8Encoding($false); $s = @(& $Exe @Arguments 2>&1 | ForEach-Object { "$_" }) }
    finally { [Console]::OutputEncoding = $avant }
    if ($LASTEXITCODE) { throw "Publication annulée : $Exe $($Arguments -join ' ') a échoué ($(($s | Select-Object -Last 3) -join ' '))" }
    $s
}

$commit = ((Invoke-Outil git @('-C', $racine, 'rev-parse', 'HEAD')) -join '').Trim()
if ($commit -notmatch '^[0-9a-f]{40}$') { throw "Publication annulée : commit illisible ($commit)." }

# Les exécutions d'un workflow pour ce commit (envoi ou lancement à la main), les plus récentes d'abord
function Get-Executions([string]$Fichier) {
    $l = (Invoke-Outil gh @('run', 'list', '--repo', $Depot, '--workflow', $Fichier, '--commit', $commit, '--limit', '20', '--json', 'databaseId,headSha,event,status,conclusion,createdAt,url')) -join "`n" | ConvertFrom-Json
    @($l | Where-Object { $_.headSha -eq $commit -and $_.event -in 'push', 'workflow_dispatch' } | Sort-Object createdAt -Descending)
}
# Une exécution réussie de release.yml a-t-elle déposé le zip ? (artefact pas encore expiré)
function Test-Artefact([string]$Id) {
    $noms = @(Invoke-Outil gh @('api', "repos/$Depot/actions/runs/$Id/artifacts", '--jq', '.artifacts[] | select(.expired == false) | .name'))
    $noms -ccontains $Artefact
}
# Le verdict des tests d'un commit : seule sa DERNIÈRE exécution compte. Un vert ancien ne couvre pas un rouge plus
# récent (audit du 08/11 : Nevermind ec176a4, vert à 17:08 puis rouge à 17:47). Une exécution relancée garde son
# numéro et prend la conclusion de sa dernière tentative. Rend : absent, en cours, rouge ou vert.
function Get-VerdictTests($Executions) {
    $t = @(@($Executions) | Where-Object { $_ } | Sort-Object createdAt -Descending)
    if (-not $t.Count) { return 'absent' }
    $d = $t[0]
    if ($d.status -ne 'completed') { return 'en cours' }
    if ($d.conclusion -ne 'success') { return 'rouge' }
    # (tests ciblés, 11/12/2026 : seule la suite complète compte avant une publication ; tests.yml nomme alors son job
    # Rust « Rust (suite complète) », réussi. Un envoi qui ne touche que quelques crates ne lance que leurs tests.)
    $jobs = @(((Invoke-Outil gh @('api', "repos/$Depot/actions/runs/$($d.databaseId)/jobs")) -join "`n" | ConvertFrom-Json).jobs)
    if (-not @($jobs | Where-Object { $_.name -ceq 'Rust (suite complète)' -and $_.conclusion -eq 'success' }).Count) { return 'ciblé' }
    'vert'
}

# 1. Les tests de GitHub de ce commit (40 minutes au plus)
if (-not $SansTest) {
    $limite = (Get-Date).AddMinutes(40)
    $testsLances = $false
    $completLance = $false
    $debutTests = Get-Date
    while ($true) {
        $t = @(Get-Executions 'tests.yml')
        $v = Get-VerdictTests $t
        # (toujours aucune exécution pour ce commit après une minute, le temps que celle de l'envoi apparaisse : les
        # tests sont lancés ici, une seule fois ; jamais en essai)
        if ($v -eq 'absent' -and -not $Essai -and -not $testsLances -and ((Get-Date) - $debutTests).TotalSeconds -gt 60) {
            $brancheTests = ((Invoke-Outil git @('-C', $racine, 'rev-parse', '--abbrev-ref', 'HEAD')) -join '').Trim()
            if ($brancheTests -eq 'HEAD') { throw 'Publication annulée : aucune branche en cours (HEAD détaché).' }
            Write-Host "Tests de GitHub (tests.yml) lancés pour le commit $commit : environ 30 minutes..."
            $null = Invoke-Outil gh @('workflow', 'run', 'tests.yml', '--repo', $Depot, '--ref', $brancheTests)
            $testsLances = $true
        }
        # (dernière exécution réussie mais ciblée : la suite complète est lancée ici pour ce commit, une seule fois ;
        # le commit de version de publier.ps1 change Cargo.lock et le numéro de version, il a donc déjà la suite complète)
        if ($v -eq 'ciblé' -and -not $Essai -and -not $completLance) {
            $brancheTests = ((Invoke-Outil git @('-C', $racine, 'rev-parse', '--abbrev-ref', 'HEAD')) -join '').Trim()
            if ($brancheTests -eq 'HEAD') { throw 'Publication annulée : aucune branche en cours (HEAD détaché).' }
            Write-Host "Les derniers tests de GitHub du commit $commit étaient ciblés : suite complète lancée (environ 15 minutes)..."
            $null = Invoke-Outil gh @('workflow', 'run', 'tests.yml', '--repo', $Depot, '--ref', $brancheTests, '-f', 'complet=true')
            $completLance = $true
        }
        if ($v -eq 'vert') { Write-Host "Tests de GitHub du commit $commit : réussis à la dernière exécution ($($t[0].url))."; break }
        if ($Essai) {
            $etat = switch ($v) {
                'en cours' { 'en cours' }
                'rouge' { "ratés à la dernière exécution ($($t[0].conclusion))" }
                'ciblé' { 'réussis, mais ciblés (pas la suite complète)' }
                default { 'pas lancés (commit pas envoyé ?)' }
            }
            Write-Host "Essai : tests de GitHub du commit $commit $etat. Une vraie publication attendrait qu'ils réussissent." -ForegroundColor Yellow
            break
        }
        if ($v -eq 'rouge') { throw "Publication annulée : la dernière exécution des tests de GitHub du commit $commit a échoué ($($t[0].conclusion)) : $($t[0].url)" }
        if ((Get-Date) -gt $limite) { throw "Publication annulée : les tests de GitHub du commit $commit n'ont pas fini en 40 minutes." }
        Start-Sleep -Seconds 15
    }
}

# 2. La construction de Jobmind (release.yml) de ce commit
function Find-Bonne {
    foreach ($r in @(Get-Executions 'release.yml' | Where-Object { $_.conclusion -eq 'success' })) {
        if (Test-Artefact ([string]$r.databaseId)) { return $r }
    }
    $null
}
$bonne = Find-Bonne
if (-not $bonne) {
    if ($Essai) {
        Write-Host "Essai : GitHub n'a pas encore construit Jobmind pour le commit $commit." -ForegroundColor Yellow
        return $null
    }
    $branche = ((Invoke-Outil git @('-C', $racine, 'rev-parse', '--abbrev-ref', 'HEAD')) -join '').Trim()
    if ($branche -eq 'HEAD') { throw 'Publication annulée : aucune branche en cours (HEAD détaché).' }
    if (-not @(Get-Executions 'release.yml' | Where-Object { $_.status -ne 'completed' }).Count) {
        Write-Host "Construction de Jobmind par GitHub (release.yml) pour le commit $commit..."
        $null = Invoke-Outil gh @('workflow', 'run', 'release.yml', '--repo', $Depot, '--ref', $branche)
    }
    $depuis = Get-Date
    $limite = $depuis.AddMinutes(40)
    $toutFini = $null
    while (-not $bonne) {
        if ((Get-Date) -gt $limite) { throw "Publication annulée : GitHub n'a pas fini de construire Jobmind pour le commit $commit en 40 minutes." }
        Start-Sleep -Seconds 15
        $bonne = Find-Bonne
        $toutes = @(Get-Executions 'release.yml')
        # (une minute de grâce : la construction lancée à la main met quelques secondes à apparaître ; puis deux minutes
        # après la fin de toutes les constructions : GitHub montre leurs fichiers un peu après les avoir dites finies.
        # Leçon de Mindcare 0.91.0 : annulée alors que la construction avait réussi et déposé le zip.)
        $finies = -not @($toutes | Where-Object { $_.status -ne 'completed' }).Count
        if (-not $finies) { $toutFini = $null } elseif (-not $toutFini) { $toutFini = Get-Date }
        if (-not $bonne -and ((Get-Date) - $depuis).TotalSeconds -gt 60 -and $finies -and ((Get-Date) - $toutFini).TotalSeconds -gt 120) {
            $derniere = if ($toutes.Count) { "$($toutes[0].conclusion) : $($toutes[0].url)" } else { 'aucune construction trouvée' }
            throw "Publication annulée : la construction GitHub de Jobmind n'a rien donné ($derniere)."
        }
    }
}

# 3. Le zip de cette construction : exactement Jobmind.zip, attesté (ce dépôt, release.yml, ce commit)
$dossier = Join-Path ([IO.Path]::GetTempPath()) "jobmind-rust-$PID"
if (Test-Path -LiteralPath $dossier) { Remove-Item -LiteralPath $dossier -Recurse -Force }
$null = Invoke-Outil gh @('run', 'download', [string]$bonne.databaseId, '--repo', $Depot, '--name', $Artefact, '--dir', $dossier)
$recus = @(Get-ChildItem -LiteralPath $dossier -Recurse -File | ForEach-Object { $_.FullName.Substring($dossier.Length + 1) })
if (($recus -join '|') -cne 'Jobmind.zip') { throw "Publication annulée : l'artefact $Artefact de la construction $($bonne.url) contient « $($recus -join ', ') » au lieu de « Jobmind.zip »." }
$zip = Join-Path $dossier 'Jobmind.zip'
# Le dépôt de Jobmind est privé (étape 13, 19/11/2026) : sur un compte GitHub gratuit, les attestations ne marchent que
# pour les dépôts publics (docs.github.com, « Artifact attestations »). Pour un dépôt privé, la construction est
# vérifiée par l'API de GitHub : cette exécution est bien celle de release.yml de ce dépôt, sur ce commit, réussie, et
# tous ses jobs ont tourné sur les machines de GitHub. Seuls Jordan et les workflows de ce dépôt peuvent y déposer un
# artefact. Si le dépôt redevient public, l'attestation reprend.
$prive = ((Invoke-Outil gh @('repo', 'view', $Depot, '--json', 'isPrivate', '--jq', '.isPrivate')) -join '').Trim()
if ($prive -eq 'true') {
    $ex = (Invoke-Outil gh @('api', "repos/$Depot/actions/runs/$($bonne.databaseId)")) -join "`n" | ConvertFrom-Json
    if ($ex.path -cne $Workflow -or $ex.head_sha -ne $commit -or $ex.conclusion -ne 'success' -or $ex.event -notin 'push', 'workflow_dispatch' -or $ex.repository.full_name -ne $Depot) {
        throw "Publication annulée : la construction $($bonne.url) n'est pas une construction réussie de $Workflow de $Depot pour le commit $commit."
    }
    $jobs = @(((Invoke-Outil gh @('api', "repos/$Depot/actions/runs/$($bonne.databaseId)/jobs")) -join "`n" | ConvertFrom-Json).jobs)
    $ailleurs = @($jobs | Where-Object { $_.runner_group_name -and $_.runner_group_name -ne 'GitHub Actions' })
    if (-not $jobs.Count -or $ailleurs.Count) { throw "Publication annulée : la construction $($bonne.url) n'a pas tourné seulement sur les machines de GitHub." }
    Write-Host "Jobmind.zip : construction $($bonne.url) vérifiée par l'API (dépôt privé : release.yml, commit $commit, machines de GitHub), SHA-256 $((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash)" -ForegroundColor Green
    return $zip
}
$ErrorActionPreference = 'Continue'
$verif = @(& gh attestation verify $zip --repo $Depot --signer-workflow "$Depot/$Workflow" --source-digest $commit --signer-digest $commit --deny-self-hosted-runners 2>&1 | ForEach-Object { "$_" })
$code = $LASTEXITCODE
$ErrorActionPreference = 'Stop'
if ($code) { throw "Publication annulée : Jobmind.zip téléchargé n'est pas attesté comme construit par $Workflow de $Depot à partir du commit $commit ($(($verif | Select-Object -Last 3) -join ' '))." }
Write-Host "Jobmind.zip : construction $($bonne.url), attestation vérifiée (dépôt, release.yml, commit $commit), SHA-256 $((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash)" -ForegroundColor Green
$zip
