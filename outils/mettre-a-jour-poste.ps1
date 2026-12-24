<#
.SYNOPSIS
    Met à jour Gescom sur ce poste : copie de secours des données, puis la
    nouvelle version installée par-dessus l'ancienne (les données restent).

.DESCRIPTION
    Dans l'ordre :
      0. le réglage du serveur (serveur.json) se lit-il ? Sinon on s'arrête là,
         avant de toucher à quoi que ce soit ;
      1. une copie de secours des données de ce poste : la caisse
         (%APPDATA%\ml.gescom.app), Équipe (%APPDATA%\ml.gescom.equipe) et le
         serveur (%ProgramData%\Gescom, et la base si serveur.json la range
         ailleurs ; le service arrêté d'abord, pour la copier au repos) ;
      2. Gescom Serveur AVEC ses fenêtres (sa page de configuration, et la
         reprise de la base d'un poste seul, D54), puis la caisse et Équipe sans
         fenêtres.
    Chaque installeur remplace la version en place, dans son dossier. RIEN n'est
    désinstallé ni effacé avant (décision du 24/12/2026, revue G1 et G4) : un
    installeur refusé par Windows laisse l'ancienne version, et la boutique vend.
    Le serveur se fait en administrateur (une fenêtre Windows le demande) ;
    la caisse et Équipe s'installent pour l'utilisateur qui lance le script
    (installMode currentUser) : ne PAS lancer tout le script en administrateur
    sous un autre compte.

.PARAMETER Dossier
    Le dossier qui contient les trois installeurs (Gescom-Serveur_*,
    Gescom_*, Gescom Equipe_*). Défaut : le dossier de ce script.

.PARAMETER SansServeur
    Ne touche pas à Gescom Serveur (une caisse d'un autre poste).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\mettre-a-jour-poste.ps1
#>

param(
    [string] $Dossier = $PSScriptRoot,
    [switch] $SansServeur,
    # Interne : la partie administrateur, relancée par le script lui-même.
    [string] $PartieAdmin = ""
)

$ErrorActionPreference = "Stop"

function Dire([string] $t, [string] $c = "Gray") { Write-Host $t -ForegroundColor $c }

# Les versions de Gescom inscrites dans Windows, machine et utilisateur.
function Installes {
    $cles = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
    Get-ItemProperty $cles -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match '^Gescom' }
}

# Le réglage de Gescom Serveur : $null s'il n'existe pas ; une erreur s'il est
# illisible. Continuer quand même mettrait le serveur sur une base vide (G2).
function Lire-ReglageServeur([string] $chemin) {
    if (-not (Test-Path -LiteralPath $chemin)) { return $null }
    try {
        $strict = New-Object System.Text.UTF8Encoding($false, $true)
        $texte = $strict.GetString([IO.File]::ReadAllBytes($chemin)).TrimStart([char]0xFEFF)
        $reglage = $texte | ConvertFrom-Json
        if ($reglage -isnot [PSCustomObject]) { throw "ce n'est pas un réglage" }
        return $reglage
    } catch {
        # Avant D59, un réglage illisible était ignoré : le serveur servait la
        # base par défaut, et les ventes y sont peut-être.
        $defaut = Join-Path (Split-Path -Parent $chemin) "gescom.db"
        $avis = if (Test-Path -LiteralPath $defaut) {
            " ATTENTION : une base existe dans $defaut ; c'est sans doute elle que le serveur servait jusqu'ici. Dans le doute, l'appeler dans la ligne « base »."
        } else { "" }
        throw ("Le réglage du serveur est illisible : $chemin ($($_.Exception.Message)). Rien n'a été touché. " +
            "Le corriger au Bloc-notes (dans un chemin, écrire / au lieu de \ ; Enregistrer sous, Encodage UTF-8), puis relancer.$avis")
    }
}

# La base fichier du serveur quand elle n'est PAS dans son dossier habituel
# (déjà copié en entier) ; $null sinon, et pour PostgreSQL.
function Trouver-BaseAilleurs($reglage, [string] $dossierHabituel) {
    if (-not $reglage -or -not $reglage.base) { return $null }
    if ($reglage.base -match '^postgres(ql)?://') { return $null }
    $base = [IO.Path]::GetFullPath($reglage.base)
    $habituel = [IO.Path]::GetFullPath($dossierHabituel).TrimEnd('\') + '\'
    if ($base.StartsWith($habituel, [StringComparison]::OrdinalIgnoreCase)) { return $null }
    $base
}

# La base et les deux fichiers que SQLite tient à côté (-wal, -shm) : sans eux,
# la copie manquerait les dernières ventes.
function Copier-Base([string] $base, [string] $cible) {
    if (-not (Test-Path -LiteralPath $base)) {
        throw "La base du serveur est introuvable : $base (disque débranché ?). Rien n'a été installé."
    }
    New-Item -ItemType Directory -Force $cible | Out-Null
    foreach ($suffixe in "", "-wal", "-shm") {
        if (Test-Path -LiteralPath "$base$suffixe") { Copy-Item -Force -LiteralPath "$base$suffixe" $cible }
    }
    Dire "  copié : $base  ->  $cible" Green
}

# Le serveur répond-il ? « En marche » pour Windows ne suffit pas : le service
# l'annonce avant d'avoir ouvert sa base.
function Attendre-Serveur($reglage) {
    $port = if ($reglage -and $reglage.port) { $reglage.port } else { 40000 }
    $hote = if ($reglage -and $reglage.hote -and $reglage.hote -notin "0.0.0.0", "::") { $reglage.hote } else { "127.0.0.1" }
    $fin = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $fin) {
        try { $null = Invoke-RestMethod "http://${hote}:$port/sante" -TimeoutSec 5; return $true } catch { Start-Sleep 2 }
    }
    $false
}

function Copier([string] $source, [string] $cible) {
    if (-not (Test-Path $source)) { Dire "  (rien à copier : $source)"; return }
    Copy-Item -Recurse -Force $source $cible
    $n = (Get-ChildItem -Recurse -File $cible | Measure-Object).Count
    Dire "  copié : $source  ->  $cible ($n fichiers)" Green
}

function Installeur([string] $motif) {
    $f = Get-ChildItem -Path $Dossier -Filter $motif -File | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $f) { throw "Installeur introuvable dans $Dossier : $motif" }
    $f.FullName
}

# ---------------------------------------------------------------------
#  La partie administrateur : le serveur (copie, puis installation).
# ---------------------------------------------------------------------
if ($PartieAdmin) {
    try {
        $secours = $PartieAdmin
        Dire "Gescom Serveur" Cyan
        $service = Get-Service GescomServeur -ErrorAction SilentlyContinue
        if ($service -and $service.Status -ne "Stopped") {
            Dire "  arrêt du service, pour copier la base au repos…"
            Stop-Service GescomServeur -Force
        }
        $donnees = Join-Path $env:ProgramData "Gescom"
        $reglage = Lire-ReglageServeur (Join-Path $donnees "serveur.json")
        Copier $donnees (Join-Path $secours "serveur-ProgramData-Gescom")
        $ailleurs = Trouver-BaseAilleurs $reglage $donnees
        if ($ailleurs) { Copier-Base $ailleurs (Join-Path $secours "serveur-base") }
        if ($reglage -and $reglage.base -match '^postgres(ql)?://') {
            Dire "  base PostgreSQL : pas copiée ici, ses sauvegardes sont celles de Gescom Serveur." Yellow
        }
        $setup = Installeur "Gescom-Serveur_*_x64-setup.exe"
        Dire "  installation de $(Split-Path -Leaf $setup) par-dessus la version en place : suivez ses fenêtres…"
        $proc = Start-Process -FilePath $setup -Wait -PassThru
        if ($proc.ExitCode -ne 0) { throw "L'installeur du serveur a rendu le code $($proc.ExitCode)." }
        # Relu : une première installation vient d'écrire le réglage.
        if (-not (Attendre-Serveur (Lire-ReglageServeur (Join-Path $donnees "serveur.json")))) {
            throw "Gescom Serveur est installé mais ne répond pas. Son journal dit pourquoi : $donnees\serveur.log. Copie de secours : $secours"
        }
        Dire "  Gescom Serveur répond." Green
        exit 0
    } catch {
        Dire "ÉCHEC (serveur) : $($_.Exception.Message)" Red
        # L'installeur n'a pas pu partir : l'ancien serveur est toujours là, on
        # le remet en marche plutôt que de laisser la boutique arrêtée.
        $service = Get-Service GescomServeur -ErrorAction SilentlyContinue
        if ($service -and $service.Status -eq "Stopped") {
            try { Start-Service GescomServeur; Dire "  Le serveur en place est remis en marche." Yellow }
            catch { Dire "  Le serveur en place n'a pas redémarré : $($_.Exception.Message)" Red }
        }
        Read-Host "Entrée pour fermer"
        exit 1
    }
}

# ---------------------------------------------------------------------
#  La partie utilisateur.
# ---------------------------------------------------------------------
$Dossier = (Resolve-Path $Dossier).Path
Dire "Mise à jour de Gescom sur ce poste" Cyan
Dire "Installeurs : $Dossier"
$avant = Installes
if ($avant) { $avant | ForEach-Object { Dire "  en place : $($_.DisplayName) $($_.DisplayVersion)" } } else { Dire "  rien d'installé." }
# Les installeurs d'abord : on ne commence rien si l'un manque.
$setupCaisse = Installeur "Gescom_*_x64-setup.exe"
$setupEquipe = Installeur "Gescom Equipe_*_x64-setup.exe"
if (-not $SansServeur) {
    $null = Installeur "Gescom-Serveur_*_x64-setup.exe"
    $null = Lire-ReglageServeur (Join-Path $env:ProgramData "Gescom\serveur.json")
}

# 1. La copie de secours.
$secours = Join-Path ([Environment]::GetFolderPath("MyDocuments")) ("Gescom-secours-avant-mise-a-jour-" + (Get-Date -Format "yyyy-MM-dd_HH-mm"))
New-Item -ItemType Directory -Force $secours | Out-Null
Dire "`n1. Copie de secours dans $secours" Cyan
# Rien d'ouvert : une fenêtre ou le serveur qu'une caisse seule a lancé
# tiendraient leurs fichiers (et la base, pendant la copie).
$ouverts = Get-Process -Name gescom, gescom-equipe, gescom-serveur -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($env:LOCALAPPDATA, [StringComparison]::OrdinalIgnoreCase) }
if ($ouverts) {
    throw "Fermez d'abord Gescom et Gescom Équipe ($(($ouverts.ProcessName | Sort-Object -Unique) -join ', ') tourne encore), puis relancez le script."
}
foreach ($app in "ml.gescom.app", "ml.gescom.equipe") {
    Copier (Join-Path $env:APPDATA $app) (Join-Path $secours $app)
}

# 2. Le serveur, en administrateur (sa propre fenêtre).
if (-not $SansServeur) {
    Dire "`n2. Gescom Serveur (une fenêtre Windows demande l'autorisation)" Cyan
    $arguments = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"", "-Dossier", "`"$Dossier`"", "-PartieAdmin", "`"$secours`"")
    $proc = Start-Process powershell -Verb RunAs -ArgumentList $arguments -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "La partie serveur a échoué (code $($proc.ExitCode)) : la caisse et Équipe n'ont pas été touchées." }
}

# La caisse et Équipe, par-dessus, pour cet utilisateur : en silence, leur
# installeur remplace la version en place, dans le même dossier.
Dire "`n3. La caisse et Gescom Équipe" Cyan
foreach ($setup in $setupCaisse, $setupEquipe) {
    Dire "  installation de $(Split-Path -Leaf $setup)…"
    $proc = Start-Process -FilePath $setup -ArgumentList "/S" -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "L'installeur $(Split-Path -Leaf $setup) a rendu le code $($proc.ExitCode). Les données n'ont pas bougé ; copie de secours : $secours" }
}

Dire "`nTerminé. Installé maintenant :" Green
Installes | ForEach-Object { Dire "  $($_.DisplayName) $($_.DisplayVersion)" Green }
Dire "Copie de secours gardée : $secours (à effacer quand tout marche)."
