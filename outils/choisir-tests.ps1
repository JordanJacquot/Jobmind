# Jobmind : choisit ce que les tests de GitHub (.github\workflows\tests.yml) relancent, d'après les fichiers changés
# entre deux commits. Seulement ce qui est touché ; la suite complète dans les cas qui touchent à tout.
#
#   & '.\outils\choisir-tests.ps1' -Avant <commit> -Apres <commit> [-Complet] [-Sortie <fichier GITHUB_OUTPUT>]
#
# Mode complet (tout, comme avant : constructions de publication, zip, contrat avec le vrai Mindset) si :
#   - -Complet (lancement à la main avec « complet ») ;
#   - -Avant vide, 000..., ou introuvable (nouvelle branche, envoi forcé) ;
#   - le changement touche rust\Cargo.lock, rust\Cargo.toml (racine du workspace), rust\rust-toolchain.toml,
#     rust\deny.toml, .github\..., ce script, un crate ajouté ou retiré, un fichier inconnu à la racine de rust ;
#   - le numéro de version de Jobmind change (rust\jobmind-app\Cargo.toml : le commit de version de outils\publier.ps1).
# Sinon (mode ciblé) :
#   - Rust : les crates qui ont un fichier changé, plus ceux qui en dépendent (lus dans les Cargo.toml du workspace) ;
#     cargo test et clippy strict seulement sur eux ; la construction d'essai si jobmind-app en fait partie ;
#   - règles Tauri de la suite (verifier-tauri.ps1) : si jobmind-app est touché ;
#   - plugins de Tauri interdits (cargo tree) : si un Cargo.toml change ;
#   - construction de publication, zip et contrat de la suite : si un de leurs scripts change (construire-rust.ps1,
#     zip-rust.ps1, verifier-zip-rust.ps1, verifier-sans-essai.ps1, entree-apps-rust.json) ;
#   - toujours, car rapides : fichiers de la suite (BOM, tirets), cargo fmt, cargo deny.
# Les autres fichiers (README, CADRAGE, maquettes, outils pas lancés par GitHub) : seulement les contrôles rapides.
param(
    [string]$Avant = '',
    [Parameter(Mandatory = $true)][string]$Apres,
    [switch]$Complet,
    [string]$Sortie = ''
)
$ErrorActionPreference = 'Stop'
$racine = Split-Path $PSScriptRoot -Parent

# git : seul son code de sortie compte
function Invoke-Git([string[]]$Arguments) {
    $ErrorActionPreference = 'Continue'
    $s = @(& git -C $racine -c core.quotepath=false @Arguments 2>$null | ForEach-Object { "$_" })
    $script:codeGit = $LASTEXITCODE
    $s
}

# La version de jobmind-app dans un commit (section [package] de son Cargo.toml)
function Get-Version([string]$Commit) {
    $section = ''
    foreach ($ligne in @(Invoke-Git @('show', "${Commit}:rust/jobmind-app/Cargo.toml"))) {
        $l = $ligne.Trim()
        if ($l.StartsWith('[')) { $section = $l; continue }
        if ($section -eq '[package]' -and $l -match '^version\s*=\s*"([^"]*)"') { return $Matches[1] }
    }
    ''
}

# Les crates du workspace (members du Cargo.toml racine) et leurs dépendances internes (path = "../jobmind-...")
$texteRacine = [IO.File]::ReadAllText((Join-Path $racine 'rust/Cargo.toml'), [Text.Encoding]::UTF8)
if ($texteRacine -notmatch '(?s)members\s*=\s*\[([^\]]*)\]') { throw 'Liste members introuvable dans rust\Cargo.toml.' }
$membres = @([regex]::Matches($Matches[1], '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
$dependances = @{}
foreach ($m in $membres) {
    $t = [IO.File]::ReadAllText((Join-Path $racine "rust/$m/Cargo.toml"), [Text.Encoding]::UTF8)
    $dependances[$m] = @([regex]::Matches($t, 'path\s*=\s*"\.\./([^"/]+)"') | ForEach-Object { $_.Groups[1].Value } | Where-Object { $membres -contains $_ } | Sort-Object -Unique)
}

$raisons = New-Object System.Collections.Generic.List[string]
$changes = @()
if ($Complet) { $raisons.Add('lancement à la main avec « complet »') }
elseif (-not $Avant -or $Avant -match '^0+$') { $raisons.Add('pas de commit précédent (nouvelle branche ou lancement à la main)') }
else {
    $null = Invoke-Git @('cat-file', '-e', "$Avant^{commit}")
    if ($codeGit) { $raisons.Add("commit précédent $Avant introuvable (envoi forcé ?)") }
    else {
        $changes = @(Invoke-Git @('diff', '--name-only', '--no-renames', $Avant, $Apres) | Where-Object { $_ })
        if ($codeGit) { throw "git diff $Avant $Apres a échoué." }
    }
}

$crates = New-Object System.Collections.Generic.HashSet[string]
$tauri = $false; $plugins = $false; $construction = $false
$scriptsConstruction = 'outils/construire-rust.ps1', 'outils/zip-rust.ps1', 'outils/verifier-zip-rust.ps1', 'outils/verifier-sans-essai.ps1', 'outils/entree-apps-rust.json'
foreach ($f in $changes) {
    if ($f -match '^\.github/' -or $f -cin 'rust/Cargo.lock', 'rust/Cargo.toml', 'rust/rust-toolchain.toml', 'rust/deny.toml', 'outils/choisir-tests.ps1') {
        $raisons.Add("$f a changé"); continue
    }
    if ($f -match '^rust/([^/]+)/') {
        $c = $Matches[1]
        if ($c -eq 'target') { continue }
        if ($membres -notcontains $c) { $raisons.Add("$f : hors des crates du workspace"); continue }
        $null = $crates.Add($c)
        if ($f -match '/Cargo\.toml$') { $plugins = $true }
        continue
    }
    if ($f -match '^rust/[^/]+$') {
        if ($f -cin 'rust/rustfmt.toml', 'rust/.gitignore') { continue }   # (cargo fmt tourne toujours)
        $raisons.Add("$f : fichier de rust inconnu"); continue
    }
    if ($scriptsConstruction -contains $f) { $construction = $true }
}
if (-not $raisons.Count -and $changes -contains 'rust/jobmind-app/Cargo.toml') {
    $va = Get-Version $Avant; $vb = Get-Version $Apres
    if ($va -cne $vb) { $raisons.Add("numéro de version de Jobmind : $va -> $vb") }
}

$complet = [bool]$raisons.Count
if ($complet) {
    foreach ($m in $membres) { $null = $crates.Add($m) }
    $tauri = $true; $plugins = $true; $construction = $true
} else {
    # Les crates qui dépendent d'un crate touché, jusqu'au bout
    do {
        $ajout = $false
        foreach ($m in $membres) {
            if (-not $crates.Contains($m) -and @($dependances[$m] | Where-Object { $crates.Contains($_) }).Count) { $null = $crates.Add($m); $ajout = $true }
        }
    } while ($ajout)
    $tauri = $crates.Contains('jobmind-app')
}
$liste = @($membres | Where-Object { $crates.Contains($_) })
$paquets = ($liste | ForEach-Object { "-p $_" }) -join ' '

$o = [ordered]@{
    complet      = $complet.ToString().ToLowerInvariant()
    rust         = ([bool]$liste.Count).ToString().ToLowerInvariant()
    paquets      = $paquets
    app          = $crates.Contains('jobmind-app').ToString().ToLowerInvariant()
    tauri        = $tauri.ToString().ToLowerInvariant()
    plugins      = $plugins.ToString().ToLowerInvariant()
    construction = $construction.ToString().ToLowerInvariant()
}
$mode = if ($complet) { "Suite complète : $($raisons -join ' ; ')" } else { "Mode ciblé : $($changes.Count) fichier(s) changé(s)" }
Write-Host $mode
foreach ($c in $o.Keys) { Write-Host "  $c = $($o[$c])" }
if ($Sortie) {
    $lignes = ($o.Keys | ForEach-Object { "$_=$($o[$_])" }) -join "`n"
    [IO.File]::AppendAllText($Sortie, "$lignes`n", (New-Object Text.UTF8Encoding($false)))
}
if ($env:GITHUB_STEP_SUMMARY) {
    $resume = "**$mode**`n`n" + (($o.Keys | ForEach-Object { "- $_ : ``$($o[$_])``" }) -join "`n") + "`n"
    [IO.File]::AppendAllText($env:GITHUB_STEP_SUMMARY, $resume, (New-Object Text.UTF8Encoding($false)))
}

# Un git qui a échoué plus haut (commit d'avant introuvable) ne doit pas faire échouer l'étape : le choix est fait.
exit 0
