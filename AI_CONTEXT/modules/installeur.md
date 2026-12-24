# Module : l'installeur

Rôle : livrer les **deux** exécutables, et faire en sorte que le second
soit trouvé et lancé.

## Ce qui manquait

`gescom-serveur.exe` n'était pas empaqueté. Un commerçant qui installait
Gescom obtenait la fenêtre — et rien pour faire tourner plusieurs
caisses. Le serveur se copiait à la main : pas de raccourci, pas de
désinstallation, pas de mise à jour. Un fichier qu'on livre sans que
personne ne sache qu'il existe n'est pas livré.

## Comment il est embarqué

Tauri embarque un exécutable supplémentaire par `externalBin`, qui exige
le **triplet de la cible** en suffixe :

```
src-tauri/binaires/gescom-serveur-x86_64-pc-windows-msvc.exe
```

Le suffixe disparaît à l'installation : le commerçant trouve
`gescom-serveur.exe` à côté de `Gescom.exe`.

[`outils/preparer_serveur.ps1`](../../outils/preparer_serveur.ps1)
compile en release et copie sous ce nom. **Il tourne avant
`npm run tauri build`** — sans lui, la compilation du crate applicatif
échoue sur `resource path … doesn't exist`.

Le dossier `src-tauri/binaires/` est ignoré par git : il se régénère.

### Deux pièges PowerShell, tous deux rencontrés

- `$ErrorActionPreference = "Stop"` fait échouer le script sur la
  première ligne que cargo écrit sur stderr — « Compiling tauri » en
  fait partie. On vérifie `$LASTEXITCODE`, qui dit la vérité.
- `cargo-tenace.ps1 build --release -p gescom-serveur` : PowerShell lit
  `-p` comme un **nom de paramètre**, cargo reçoit `build --release`
  seul, et compile tout l'espace de travail — dont le crate applicatif,
  qui exige le binaire qu'on est en train de fabriquer. D'où
  `-Arguments @("build", "--release", "-p", "gescom-serveur")`.

## Les raccourcis

[`src-tauri/nsis/hooks.nsh`](../../src-tauri/nsis/hooks.nsh), déclaré par
`bundle.windows.nsis.installerHooks`.

- **Menu Démarrer** — « Gescom Serveur », à côté de l'application.
- **Démarrage de la session** — un serveur qu'il faut penser à lancer
  chaque matin est un serveur qui ne tournera pas : les caisses
  afficheraient « Serveur injoignable » et personne ne ferait le lien
  avec la fenêtre noire qu'on a oublié d'ouvrir.

Dans le démarrage de **l'utilisateur**, pas en service Windows : un
service demanderait les droits administrateur que cet installeur n'a pas
(`installMode: currentUser`) et un enveloppeur de service en plus. Le
poste principal d'une boutique reste allumé sur une session ouverte.

**Sur une caisse, ce serveur s'efface** (25/10/2026,
[role_poste.rs](../../src-tauri/serveur/src/role_poste.rs)) : lancé sans
`--base`, il lit `poste.json` et s'arrête si le poste est la caisse
d'une **autre** machine — le journal dit pourquoi. Dans le doute (poste
sur `127.0.0.1`, adresse de cette machine, nom introuvable), il tourne.
Sur le poste qui garde la base, la fenêtre le lance aussi elle-même
s'il ne répond pas (`reseau.rs`, `demarrer_serveur_local`).

À la **désinstallation**, `taskkill` sur le serveur avant de retirer les
fichiers : tant qu'il tourne, il tient la base ouverte et la
désinstallation échoue avec un message incompréhensible.

## L'installeur du serveur (19/09/2026, D12)

Un second installeur, **à part**, avec les droits administrateur :

```
.\outils\construire_installeur_serveur.ps1   → dist\Gescom-Serveur_<version>_x64-setup.exe
```

Il compile en release le service et la fenêtre (`--features
tauri/custom-protocol`, comme `tauri build` ; sa page est dans le crate,
pas de npm), signe les deux exécutables (`outils\signer.ps1`,
certificat auto-signé créé une fois dans `Cert:\CurrentUser\My`, partie
publique exportée en `gescom.cer`), empaquette
(`outils\installeur_serveur.nsi`, makensis de `%LOCALAPPDATA%\tauri\NSIS`)
et signe l'installeur. 2,4 Mo sans la fenêtre ; **4,2 Mo avec elle**
(version 0.2.0, construit le 28/10/2026, pas encore installé).

**Piège** (27/10/2026) : un serveur lancé à la main dont on change le
port depuis la console crée `ProgramData\Gescom\serveur.json` (port et
écoute seulement). Si l'installeur du serveur passe ensuite sur ce poste,
il voit un fichier existant et saute sa page de configuration : la base
du service sera celle par défaut (`ProgramData\Gescom\gescom.db`).

Ce que l'installeur fait sur la machine, dans l'ordre : copie
l'exécutable — et, depuis le 27/10/2026, la fenêtre
`gescom-serveur-fenetre.exe` (D25, [serveur-fenetre.md](serveur-fenetre.md)) —
dans `Program Files\Gescom Serveur` ; `certutil -addstore`
dans `Root` et `TrustedPublisher` ; écrit `%ProgramData%\Gescom\
serveur.json` (base, port — une page de l'assistant, **jamais par-dessus
une configuration existante** ; depuis D59, par
`gescom-serveur --ecrire-configuration`, `FileWrite` écrivant en ANSI) ; `netsh advfirewall` sur la plage TCP 40000-40100 (« Gescom serveur ») et,
depuis le 27/10, UDP 40000 (« Gescom serveur (recherche) », pour
« Rechercher le serveur »), profils Domaine + Privé ;
`gescom-serveur.exe --installer-service` ; au menu Démarrer, **« Gescom
Serveur »** (la fenêtre, qui suit un port changé depuis la console),
à côté de « Console du serveur » (lien figé au port de l'installation),
du journal et de la configuration. Une mise à jour ferme la fenêtre
ouverte (`taskkill`) avant de la remplacer. WebView2 n'est pas embarqué
(présent sur Windows 11 et les Windows 10 à jour). La
désinstallation défait tout et **garde** `ProgramData\Gescom` (base,
journal, sauvegardes). Une mise à jour arrête le service, remplace,
relance.

**Le service** (`serveur/src/service.rs`, `windows-sys` seul) :
`--installer-service` / `--desinstaller-service` passent par `sc.exe`
(démarrage automatique, relance 5 s / 30 s / 60 s) ; `--service` est le
chemin lancé par le gestionnaire : `StartServiceCtrlDispatcherW`,
gestionnaire de contrôle, `SetStdHandle` pour envoyer `println!` dans
`serveur.log`, configuration lue dans `serveur.json` (les arguments de
la ligne de commande passent devant ; clés `base`, `port`, `hote`,
`sauvegardes`, `journal`). Depuis le 20/09/2026 le même fichier reçoit
le journal technique structuré (`journal_technique.rs`) : horodatage,
niveau, contexte. La boucle d'écoute est non
bloquante (`accept` toutes les 200 ms) : `sc stop` répond en moins de
5 s et révoque les sessions.

Pas testé en élevé depuis la session d'écriture (UAC bloqué) : c'est
la section A de [TESTS-MANUELS.md](../../TESTS-MANUELS.md), et
`scratchpad/test_service.ps1` le déroule sur une base jetable.

## Ne rien perdre (01/11/2026, D54)

- **La désinstallation ne touche jamais aux données.** La case
  « Supprimer les données de l'application » du modèle NSIS de Tauri
  (`RmDir /r $APPDATA\<identifiant>`) est retirée par les crochets, sans
  recopier le modèle : [`src-tauri/nsis/donnees_gardees.nsh`](../../src-tauri/nsis/donnees_gardees.nsh)
  redéfinit `__NSD_CheckBox_STYLE` sans `WS_VISIBLE` (la case est créée
  invisible) et `NSIS_HOOK_PREUNINSTALL` remet
  `$DeleteAppDataCheckboxState` à 0. Inclus par `hooks.nsh` (la caisse,
  qui dit aussi où restent les données sur la page de confirmation) et
  `hooks-equipe.nsh` (Équipe, `equipe/tauri.conf.json`). Un changement
  de modèle chez Tauri fait échouer la compilation (`!undef`, variable
  inconnue), jamais un effacement silencieux.
- **L'installeur du serveur reprend la base d'un poste seul**
  (`outils/installeur_serveur.nsi`, `ReprendreBasePoste`) : Gescom fermé
  exigé (`ExigerGescomFerme`), tout `gescom-serveur.exe` arrêté, puis
  `gescom-serveur --reprendre "$APPDATA\ml.gescom.app\gescom.db"
  --examiner --installeur` → code de sortie (`noyau::reprise::codes`) et
  une ligne ASCII (`2 ventes|210 articles|5 clients|31/10/2026`) ; les
  textes accentués sont dans le script, pas dans la sortie capturée.
  Sur Oui, la même commande sans `--examiner`. Le tout avant
  `--installer-service`.
- **Encodage** : `installeur_serveur.nsi` porte un BOM UTF-8 — sans lui,
  makensis le lisait en ACP. `hooks*.nsh` sont lus en UTF-8 parce que
  Tauri passe `-INPUTCHARSET UTF8`.
- **Vérifier sans installer** : compiler dans `%TEMP%` avec des fichiers
  factices et `makensis -V4` (le journal montre chaque instruction
  développée) ; pour les crochets, le `installer.nsi` rendu par le
  dernier `tauri build` (`target/release/nsis/x64/`) avec l'`!include`
  ajouté après `${StrLoc}`, là où le modèle le met.

## Un réglage illisible, et la mise à jour (24/12/2026, D59)

- **Avant de rien changer**, `EssayerLeNouveauServeur` sort le nouveau
  `gescom-serveur.exe` dans `$PLUGINSDIR` et lance
  `--verifier-configuration` : 0, on continue ; 3, `serveur.json` ne se
  lit pas ; autre chose, Windows a bloqué le programme. Dans les deux
  derniers cas, l'installeur s'arrête et l'ancien serveur continue.
- **`serveur.json` illisible** (`noyau::fichier_reglage`) : le service
  écrit pourquoi dans `serveur.log` et s'arrête ; le serveur lancé sans
  `--base` et `--reprendre` aussi (code 3) ; la fenêtre de la caisse ne
  lance pas de serveur à sa place ; la fenêtre Gescom Serveur l'affiche.
- **`outils/mettre-a-jour-poste.ps1`** ne désinstalle rien : chaque
  installeur passe par-dessus. Il vérifie `serveur.json` d'abord, copie
  la base là où elle est (avec `-wal` et `-shm`), attend `/sante`, et
  remet l'ancien service en marche si l'installeur n'a pas pu partir.

## Ce que l'installeur ne fait pas

### Le pare-feu

`installMode: currentUser` — pas de droits administrateur, donc aucune
règle de pare-feu n'est posée. Elle échouerait en silence, et **laisser
croire que le réseau est ouvert est pire que ne rien faire**.

Le serveur affiche lui-même la commande à lancer, à chaque démarrage,
tant que la règle manque (`reseau_local.rs`) : depuis D54, la ligne
`netsh` exacte (`commande_parefeu_tcp/udp`, testée contre
`installeur_serveur.nsi`), plus `outils\parefeu.ps1`, qui n'est livré
nulle part.

### La signature

L'installeur de la **fenêtre** n'est pas signé (D5). Celui du
**serveur** l'est, en auto-signé (D5 révisée) : l'avertissement reste
ailleurs, disparaît sur la machine du serveur une fois le certificat
enregistré, et une modification après signature se voit. Voir
[environnement-windows.md](environnement-windows.md).

## La taille : 267 Mo

`webviewInstallMode: offlineInstaller` embarque le runtime WebView2
complet — **258 Mo sur les 267** (le 28/10/2026 : 205 sur 213,5, la
version de WebView2 change la taille). C'est cohérent avec un produit
local-first destiné à des postes sans Internet garanti, et c'est parfait
sur une clé USB.

Pour un téléchargement, `downloadBootstrapper` ramènerait l'installeur
à une vingtaine de méga-octets, au prix d'une connexion obligatoire
pendant l'installation. C'est un arbitrage commercial, pas technique.

## Vérifier ce qui est réellement livré

```bash
7z l target/release/bundle/nsis/Gescom_1.12.0_x64-setup.exe
```

`strings` ne montre rien : NSIS compresse sa charge utile en LZMA.

Mesuré sur la version 1.12.0 — 9 fichiers, dont :

| fichier | taille |
|---|---|
| `gescom.exe` | 16,4 Mo |
| `gescom-serveur.exe` | **5,1 Mo** |
| `MicrosoftEdgeWebView2RuntimeInstaller.exe` | 258,6 Mo |

Le binaire release du serveur a été démarré sur une base neuve : il
amorce, annonce les comptes créés, répond sur `/sante` et délivre un
jeton.
