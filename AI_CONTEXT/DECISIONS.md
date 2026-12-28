# Tout ce qui restait ouvert, tranché

Le multi-dossier a son propre document :
[PLAN-MULTISOCIETE.md](PLAN-MULTISOCIETE.md). Celui-ci règle **tout le
reste** — les points qui traînaient sans décision et qui, chacun,
pouvaient bloquer un travail au moment de s'y mettre.

Même règle que partout ici : les chiffres sont **mesurés**, jamais
estimés. Écrit le 11 septembre 2026.

---

## D1 — Dans le code, un magasin s'appelle toujours `depot`

À l'écran, « dépôt » est devenu « magasin ». À l'intérieur, le logiciel
dit encore `depot` : la colonne, les fonctions, les identifiants.

| | coût | gain |
|---|---|---|
| **Laisser `depot` dans le code** | un décalage permanent entre l'écran et le code | aucun risque |
| Renommer partout | ~200 requêtes et une migration de base | aucun gain visible pour toi |

**Décision : on ne renomme pas.** Le commerçant lit « magasin », le
code dit `depot`, et la correspondance est écrite une fois pour toutes
dans le glossaire du chapitre 2 du plan.

Renommer ne changerait **rien** à ce que tu vois. Ce serait 200
occasions de casser quelque chose pour un bénéfice qui n'existe que
pour celui qui lit le code — c'est-à-dire moi.

---

## D2 — Les dates sortent du SQL

C'est la décision la plus utile de ce document, et elle ne se contente
pas de rendre le code portable.

### Le problème

Neuf endroits calculent un nombre de jours **à l'intérieur** de la
requête :

```sql
WHERE julianday('now') - julianday(cree_le) > 15
```

`julianday` n'existe pas dans PostgreSQL. Mais le vrai défaut est
ailleurs : cette requête demande l'heure **à la base de données**. Or
l'heure qui fait foi est celle du serveur. Un décalage entre les deux —
fuseau, horloge non réglée — et un chèque de 14 jours est compté pour
16. Le code porte d'ailleurs déjà un `'localtime'` collé à un endroit
et absent ailleurs : les deux ne donnent pas le même résultat.

### La décision

**Le calcul se fait en Rust, et le SQL ne fait plus que comparer.**

```sql
WHERE cree_le < ?1        -- ?1 = aujourd'hui moins 15 jours
```

Trois gains d'un coup :

1. **Portable** : une comparaison de texte marche sur les deux moteurs,
   puisque les dates sont rangées en clair (`2026-09-11T14:30:00`).
2. **Juste** : une seule horloge, celle du serveur. Plus de question de
   fuseau.
3. **Rapide** : une comparaison peut se servir d'un index ; un calcul
   sur chaque ligne, non. Sur une base de plusieurs années de ventes,
   la différence se voit.

Et pour les endroits qui **affichent** un nombre de jours de retard : la
requête rend la date, Rust calcule les jours au moment de composer la
réponse.

> Avant : « donne-moi les ventes dont l'âge dépasse 30 jours »
> Après : « donne-moi les ventes antérieures au 12 août »

---

## D3 — Les autres constructions : la table de correspondance

**54 occurrences mesurées**, réparties ainsi :

| ce qu'on écrit aujourd'hui | nb | ce qu'on écrira |
|---|---|---|
| `INSERT OR IGNORE INTO t …` | 26 | `INSERT INTO t … ON CONFLICT DO NOTHING` |
| `julianday(a) - julianday(b)` | 9 | une borne calculée en Rust (D2) |
| `strftime('%Y-%m', d)` | 5 | `substr(d, 1, 7)` |
| `substr(x, -5)` | 5 | `substr(x, length(x) - 4, 5)` |
| `date('now')`, `datetime('now')` | 6 | la date, passée en paramètre depuis Rust |
| `INSERT OR REPLACE INTO t …` | 3 | `ON CONFLICT (…) DO UPDATE SET …` |

Les découpages de date marchent parce que les dates sont rangées en
clair : le mois d'une date ISO, ce sont toujours les caractères 6 et 7.
`strftime('%m', d)` devient `substr(d, 6, 2)`.

### Deux règles qui vont avec

**Jamais deux variantes.** On n'écrit pas « si PostgreSQL alors ceci,
sinon cela ». On écrit du SQL que les deux moteurs acceptent. Deux
variantes, ce sont deux comportements à vérifier, et un jour l'une des
deux corrigée seule.

**On les réécrit module par module, avec le reste.** Pas de campagne
séparée : quand un module passe à PostgreSQL, ses constructions sont
traduites au passage, et ses scénarios le vérifient. Une campagne
séparée toucherait du code qu'on ne teste pas ce jour-là.

---

## D4 — Les sauvegardes : pg_dump, deux endroits

Tu avais écarté les sauvegardes en pensant au code. La question posée
sur les DONNÉES, la réponse est venue : on les fait.

> Il s'agit de tes ventes, tes clients, tes dettes. Si le disque du
> serveur lâche un mardi, les commits de GitHub ne te rendent pas les
> factures de l'année.

Et à Bamako, ce n'est pas une hypothèse d'école : coupures, surtensions,
vol du poste.

### Ce qui existe et ce qui manque

La sauvegarde actuelle utilise `VACUUM INTO`, une commande SQLite. **Elle
n'existe pas dans PostgreSQL.** Le jour où le serveur tourne sur
PostgreSQL, le bouton « Sauvegarder » ne fait plus rien d'utile.

### Décision

**Deux copies, deux endroits, automatiquement.**

| | |
|---|---|
| quoi | `pg_dump` — un fichier lisible, restaurable sur une autre machine |
| quand | tous les soirs, plus à la clôture de caisse |
| où | le disque du serveur **et** une clé ou un disque externe |
| garde | les 30 derniers jours, puis un par mois |

Le point qui compte plus que tout le reste : **une sauvegarde qu'on n'a
jamais restaurée n'est pas une sauvegarde.** L'écran doit proposer une
restauration d'essai, et le manuel doit dire de la faire une fois.

**Confirmé le 11/09/2026 : on fait `pg_dump`.**

**La restauration, le 20/09/2026** : `gescom-serveur --restaurer
FICHIER [--base …]`, serveur **arrêté**, depuis la machine du serveur.
Pas de bouton dans l'application : restaurer écrase tout ce qui a été
saisi depuis la sauvegarde, et un geste qui efface une journée de ventes
ne se fait pas d'un clic depuis une caisse. Sur SQLite, la base en place
est gardée à côté (`.avant-restauration-<date>`) ; sur PostgreSQL,
`pg_restore --clean --if-exists` remplace les tables. Un test de route
rejoue le cycle complet (sauvegarde, restauration, redémarrage).

---

## D5 — L'installeur n'est pas signé, et voici quand ça changera

Aujourd'hui : pas de signature. Windows affiche un avertissement à
chaque installation, qu'il faut écarter à la main.

**Décision : on ne signe pas tant que tu installes toi-même.** Tu es sur
place, tu sais ce que tu installes, l'avertissement ne t'apprend rien.

**Le jour où ça change :** quand un commerçant téléchargera Gescom sans
que tu sois derrière lui. À ce moment-là, l'avertissement ne dit plus
« fais attention », il dit « ce logiciel n'est pas fiable », et personne
n'installe. C'est le déclencheur, pas une date.

**Révisée le 19/09/2026 — l'installeur du serveur est signé, en
auto-signé.** Ça ne fait pas taire SmartScreen ailleurs (la chaîne de
confiance reste inconnue), mais l'installeur enregistre le certificat
comme éditeur de confiance de **la machine du serveur** : sur celle-là,
les mises à jour suivantes ne posent plus la question, et un fichier
modifié après signature ne s'installe plus. La clé privée reste dans le
magasin de l'utilisateur qui construit ; seule la partie publique
(`gescom.cer`) voyage. Le jour du certificat acheté, `outils\signer.ps1`
change d'empreinte, rien d'autre. → [installeur.md](modules/installeur.md)

---

## D6 — Le compte tout-puissant : aucun, et une commande de secours

Le rôle `superadmin` existe. **Personne ne le porte.** L'amorçage crée
deux comptes : `admin` (patron) et `employe`, tous deux obligés de
changer leur mot de passe à la première connexion.

Deux façons de combler le trou :

| | ce que ça donne | |
|---|---|---|
| un compte de secours livré | un identifiant et un mot de passe connus de tous ceux qui ont lu la documentation | **refusé** |
| **une commande sur le serveur** | il faut être devant la machine pour s'en servir | **retenu** |

**Décision : une commande du serveur**, du genre
`gescom-serveur --promouvoir admin`.

Le raisonnement : **qui est devant le serveur a déjà tout.** Il peut
lire la base, la copier, l'effacer. Lui donner un moyen propre de se
redonner les droits n'ouvre aucune porte qui ne soit déjà ouverte. Un
compte livré, lui, s'utilise depuis n'importe quelle caisse du magasin.

---

## D7 — Les permissions par personne : l'écran se fait

Les commandes existent, l'écran non. Ce sont les droits qu'on ajoute ou
retire **à une personne**, en plus de son rôle.

> Modibo est caissier, mais c'est lui qui reçoit les livraisons. Tu lui
> ajoutes « entrer du stock » sans en faire un magasinier.

**Décision : on fait l'écran**, dans la fiche utilisateur : la liste des
permissions, cochées par le rôle, avec la possibilité d'en ajouter ou
d'en retirer une.

Sans écran, ces commandes sont du code mort qui finit par se casser
sans que personne le remarque.

---

## D8 — Les images depuis une caisse : on envoie le fichier, pas son nom

Aujourd'hui, changer le logo depuis une caisse envoie au serveur le
**chemin** du fichier — `C:\Users\Awa\Bureau\logo.png`. Ce chemin ne
désigne rien chez le serveur, qui est une autre machine.

**Décision : la caisse lit le fichier et en envoie le contenu.** Le
serveur le range et le sert ensuite à toutes les caisses.

> Awa change le logo depuis sa caisse. Le lendemain, les factures
> imprimées aux trois comptoirs portent le nouveau logo, sans que
> personne n'ait touché aux deux autres postes.

---

## D9 — L'entretien de la base est un travail de serveur

`entretenir_base` (réorganiser les index, compacter) est aujourd'hui
une commande locale. Sur une caisse, elle ne sert à rien : la base
n'est pas là.

**Décision : elle passe dans la console du serveur**, avec les autres
opérations d'administration, et disparaît de l'écran des caisses.

---

## D10 — Le mot de passe de la base ne rentre pas dans le dépôt

L'adresse de connexion contient un mot de passe.

**Décision, déjà appliquée, écrite ici pour qu'elle ne se perde pas :**
elle vit dans `poste.json` ou dans une variable d'environnement. Jamais
dans le code, jamais dans un document versionné, jamais dans un exemple
de la documentation.

---

## D11 — Débrancher SQLite : ce que ça veut dire vraiment

Tu as dit « on débranche tout de SQLite ». En allant voir, j'ai trouvé
un fait qui change l'ordre des travaux, et je préfère le poser ici
plutôt que de le découvrir au milieu du portage.

### Le fait

**Le serveur ne sait pas ouvrir PostgreSQL.** Pas « il est mal
configuré » : il n'en a pas le code. Il ouvre sa base avec
`persistance::ouvrir_base`, qui ne connaît que SQLite, et il passe
ensuite cette connexion SQLite à ses **186 commandes**.

> Lui donner une adresse `postgresql://…` ne le ferait pas basculer :
> il créerait un fichier SQLite portant ce nom bizarre, l'amorcerait,
> et tout marcherait — sur une base vide. C'est le genre de panne qui
> ne dit rien.

Ce n'est donc pas une impression de ta part : **ta base est
effectivement SQLite, et elle ne peut pas être autre chose
aujourd'hui.**

### Ce que ça change dans l'ordre des travaux

Porter la vente et la facture était présenté comme « le dernier gros
morceau avant qu'une boutique tourne sur PostgreSQL ». C'est
nécessaire, mais **ce n'est pas suffisant** : même parfaitement
portées, elles ne serviraient à rien tant que le serveur ne peut pas
ouvrir une connexion PostgreSQL pour les appeler.

**Décision : le serveur tient une `Base`, pas une `Connection`.**

| | mesuré |
|---|---|
| commandes servies | 187 |
| endroits qui reçoivent la connexion SQLite | 186 |

Ces 186 endroits ne se convertissent pas tous d'un coup — la façade
existe précisément pour éviter ça. Le serveur tiendra les deux pendant
la transition : une `Base` pour ce qui est porté, et la connexion
SQLite pour le reste, **tant que la cible est un fichier**. Dès que la
cible est une adresse PostgreSQL, une commande non portée doit **refuser
clairement**, et non retomber en silence sur une base vide.

> « Cette opération n'est pas encore disponible sur PostgreSQL » est un
> mauvais message. C'est quand même mille fois mieux qu'une vente
> enregistrée là où personne ne la lira.

### L'ordre qui en découle

1. ~~Le serveur accepte une adresse PostgreSQL et tient une `Base`.~~
   **Fait le 11/09/2026.**
2. ~~Les commandes non portées refusent franchement sur PostgreSQL.~~
   **Fait le 11/09/2026**, dans le même geste.
3. La vente et la facture — le plus gros morceau, et le plus délicat.
   **Portées dans le noyau** (`creer_vente_sur_base`,
   `valider_facture_sur_base`, testées), **mais pas encore branchées** :
   voir le point ⚠️ ci-dessous.
4. Le reste des commandes, module par module.

#### Les points 1 et 2, en détail

`gescom-serveur` accepte désormais `--base postgresql://…` aussi bien
qu'un chemin de fichier. Ce qu'il fait de chaque cas :

| | fichier (aujourd'hui) | PostgreSQL |
|---|---|---|
| `Connection` SQLite (186 commandes) | ouverte, comme avant — **rien ne change** | `None` : aucune n'existe |
| `Base` | une **seconde** connexion vers le même fichier (WAL le permet) | l'unique connexion |
| une commande non portée appelée | fonctionne, comme avant | refuse avec « n'est pas encore disponible sur PostgreSQL », **avant** de toucher au registre |
| `/sante` | comme avant | répond quand même — c'est la route qu'un poste interroge *avant* tout jeton |
| sauvegarde automatique | comme avant (`VACUUM INTO`) | désactivée, refuse clairement (D4 : `pg_dump` pas encore écrit) |

Zéro changement de comportement sur une cible fichier — c'était la
condition. `Serveur.conn` est passé de `Mutex<Connection>` à
`Option<Mutex<Connection>>`, et chaque appelant (six endroits dans
`api.rs`, plus `sauvegarde.rs`) refuse au lieu de paniquer ou de
retomber sur une base vide.

✅ **Corrigé le 11/09/2026, le même jour : l'authentification est
portée.** `sessions` et `portes::permissions_de` l'étaient déjà —
trouvés en lisant le code, pas refaits. Il manquait
`postes::inscrire_ou_retrouver` ; écrit (`inscrire_ou_retrouver_sur`,
`lire_sur`). `api.rs` bascule `connexion`, `déconnexion`,
`authentifier` et le contrôle de permission de `/rpc` sur `srv.base`
**sans condition de moteur** — SQLite et PostgreSQL empruntent
désormais le même chemin pour se connecter. `/sante` compte aussi les
sessions actives sur les deux moteurs (`sessions::lister_actives_sur`).

12 scénarios dans
[auth_base.rs](../src-tauri/noyau/tests/auth_base.rs), dont le login
complet rejoué de bout en bout — identifier le compte, vérifier le mot
de passe, inscrire le poste, ouvrir la session, lire les permissions —
exactement dans l'ordre où `api.rs::connexion` le fait.

**Ce qui reste vrai** : les 186 commandes de vente, stock, pièces sont
encore sur `Connection` et refusent sur PostgreSQL avec le message
prévu plus haut. C'était le morceau suivant — module par module,
comme prévu — et douze d'entre elles sont faites, le même jour :

### Douze commandes branchées — **fait le 11/09/2026**

`Registre::aussi_sur_base(nom, poignee_base)` complète une entrée déjà
enregistrée avec sa version `Base` — appelée seulement quand `conn` est
absent (PostgreSQL). Zéro risque sur une cible fichier : `poignee`
(`Connection`) reste l'unique chemin tant qu'il existe.

Branchées : le comptoir entier (`lire_clients`, `lire_client_generique`,
`lire_depots`, `lire_depot_defaut`, `lire_articles_avec_unites`,
`creer_client_rapide`, `creer_article_rapide`, `modifier_client`,
`lire_clients_avec_creances`, `lire_config_scanner`), et les deux qui
comptent le plus : `creer_vente`, `valider_facture`.

**Une caisse connectée à un serveur PostgreSQL peut désormais vendre.**

### Les 186 branchées — **fait le 12/09/2026**

Le reste a suivi le même chemin, en huit lots d'une journée (pièces,
achats, retours ; réglages ; journal et rapports ; dépôts, avoirs,
créances ; fournisseurs ; listes et livraisons ; caisse et système).
186 des 187 commandes ont leur version `Base` ; la 187e ne lit pas la
base. Le tableau des lots est dans [ETAPES.md](ETAPES.md).

Ce que D11 a coûté, et qu'on ne referait pas autrement : **le trait
`Acces`** (`Base` et `Transaction` sous une même signature), sans lequel
chaque aide partagée aurait existé en deux copies ; et **le filet**
`tests/schema_commun.rs`, qui compare la base de la fenêtre à celle du
serveur — sept colonnes ou tables n'existaient que d'un côté.

Ce qui s'est décidé en route, sans nouvelle case :
- une commande **refuse** sur PostgreSQL ce qu'elle ne sait pas y faire,
  plutôt que de faire semblant — la copie de sauvegarde l'a été un
  après-midi, le temps d'écrire `pg_dump` (D4, fait) ;
- les écarts de moteur se règlent **une fois en SQL commun ou en Rust**,
  jamais en deux variantes (D3 tenue : `jours_depuis`, `SUBSTR`,
  `ON CONFLICT DO NOTHING`, sous-requête au lieu d'un alias dans
  `HAVING`) ;
- les versions `Base` corrigent au passage ce que les versions SQLite
  toléraient : recherches insensibles à la casse sur les deux moteurs,
  paramètres liés partout, transactions autour des écritures composées.

## Ce qui n'est pas une décision, mais un travail à faire

Ces points ne demandent pas d'arbitrage — seulement qu'on s'y mette :

- **Une vraie impression papier**, jamais essayée à la main. Le
  glisser-déposer du pied de page non plus.
- **La fenêtre en mode caisse**, jamais utilisée pour de bon : tous les
  essais sont passés par le navigateur.

Ce sont les deux endroits où un défaut ne se verra qu'en s'en servant.

## D49 — L'accueil du jour d'Équipe (29/10/2026)

**Le besoin** (PLAN-EQUIPE § 5, EQ-3) : en ouvrant Équipe, ce qui attend
la personne connectée — ses rappels dus, les fiches de paie en brouillon,
les fiches validées pas soldées, les avances en cours — chaque ligne
menant à l'écran, selon ses droits.

**Retenu** (sept choix posés, acceptés le 29/10/2026) :

1. **Une commande qui rassemble**, `lire_accueil_equipe`, ouverte à toute
   session (`equipe_jour::accueil_sur`). Les fiches à solder couvrent
   plusieurs mois et `lire_fiches_paie` exige une période : avec quatre
   lectures, l'écran bouclerait sur les mois et additionnerait. Une
   réponse : un endroit où juger les droits, un seul à tester.
2. **Un bloc n'existe que pour qui a le droit de le lire**, règle pure
   `coeur::lecture::accueil_equipe` à côté de C-1 : ses rappels
   (`crm:suivre`, ceux attribués à la personne de la session — D26, pas
   un paramètre de l'écran) ; brouillons et fiches à solder
   (`paie:preparer` ou `paie:valider`, la règle de `lire_fiches_paie`) ;
   avances en cours (`personnel:avancer` ou la paie, la règle de
   `lire_avances`), **le total seulement avec la paie** — qui n'a que
   `personnel:avancer` voit le nombre de personnes. Écart assumé avec
   Paie → Avances : l'accueil reste ouvert devant le comptoir. Un bloc
   sans droit n'est **ni calculé ni rendu** ; un montant non lisible vaut
   `null`, jamais 0. Un caissier voit ses rappels ; le patron, tout.
3. **« Dû » = aujourd'hui et en retard** (`quand <= aujourd'hui`, pas
   fait), « dont N en retard ». Aujourd'hui = l'horloge du serveur
   (Bamako est à UTC+0). Les rappels à venir restent dans « Mes rappels ».
4. **Toutes les périodes du dossier** : un brouillon de septembre oublié
   est ce qu'il faut voir. Brouillons : nombre et net total. À solder :
   validées dont le reste à verser est positif (`coeur::paie::reste_a_verser`,
   le calcul de la fiche), les remplacées non. Avances : ouvertes, montant
   au-delà du retenu. Chaque tuile nomme la période la plus ancienne.
5. **Chaque tuile mène à l'écran** : Suivi clients → « Mes rappels » ;
   Paie → « Fiches du mois » ; Paie → « Avances » (une propriété `vue`
   facultative sur `Paie` et `SuiviClients`). Risque nommé : la session
   « Onglets de la paie » retouche ces onglets — une ligne à résoudre à
   la fusion. FichesPaie s'ouvre sur le mois courant : le sous-titre
   nomme le mois ; le lien jusqu'au mois, après la fusion des onglets.
6. **Un bloc « Aujourd'hui »** au-dessus des modules, `KpiPetit` dans
   `GRILLE`, chaque tuile dans un bouton (`KpiVerre` inchangé). Une tuile
   à 0 reste (« rien en attente ») ; une lecture qui échoue le dit, les
   modules restent. La grille des modules ne change pas.
7. **Les prêts (EQ-1)** : une tuile de plus après fusion.

**Mise en œuvre.** `noyau/src/equipe_jour.rs`, `coeur::lecture::accueil_equipe`,
`lire_accueil_equipe` dans `socle.rs`, `src/equipe/Accueil.tsx`. Tests :
`noyau/tests/equipe_jour_base.rs`.

---

## Récapitulatif

| | décision |
|---|---|
| D1 | `depot` reste `depot` dans le code ; « magasin » à l'écran |
| D2 | les calculs de dates passent en Rust, le SQL ne fait que comparer |
| D3 | 54 constructions traduites module par module, jamais deux variantes |
| D4 | `pg_dump` tous les soirs, deux endroits, restauration à essayer — **branché le 12/09/2026**, `--restaurer` **le 20/09/2026** |
| D5 | pas de signature tant que tu installes toi-même |
| D6 | aucun compte de secours ; une commande sur le serveur |
| D7 | l'écran des permissions par personne se fait |
| D8 | les images voyagent par leur contenu, pas par leur chemin |
| D9 | l'entretien de la base passe côté serveur |
| D10 | le mot de passe de la base reste hors du dépôt |
| D11 | le serveur tient une `Base` ; sur PostgreSQL, une commande non portée **refuse** au lieu de retomber sur SQLite — **186/187 portées le 12/09/2026** ; **dépassée par D22 le 23/09/2026 (v3 D-2)** : le chemin `Connection` du serveur est parti |
| D12 | le serveur est un **service Windows** (`GescomServeur`), installé à part, en administrateur ; il démarre avec la machine et se relance seul |
| D56 | **l'avance étalée par mois civil** (comme le prêt : ce que la première quinzaine a retenu se déduit de la seconde) ; **la commission d'une vente annulée se reprend** sur la fiche dont la période contient l'annulation ou la suit, ligne `reprise_commission` qui nomme la vente, 661 au crédit, bornée au net (le reste se reporte) ; rien n'est réécrit sur la fiche validée |
| D55 | **trouver le serveur depuis l'écran de connexion** : lien « Réglage du serveur » sur une caisse d'un autre poste et dans Équipe (rechercher comme D40, ou taper ; essayée avant d'être enregistrée) ; Équipe garde son adresse dans `equipe.json`, qui passe devant la caisse ; la connexion dit « le serveur ne répond pas » ; l'écran mort d'Équipe part |
| D47 | **le prêt au personnel** : une avance de nature `pret` (même table) ; `paie:valider` ; échéance fixe par mois civil, reculable de 3 mois, une échéance manquée allonge le prêt ; avances d'abord ; un seul prêt en cours ; soldé calculé ; au départ, tout le reste sur la dernière fiche, puis remboursement ou remise (658) |
| D42 | **le tiroir, l'avance, la commission** (les questions de D41) : case « pris dans le tiroir » qui écrit la sortie de caisse, sinon hors caisse ; l'avance s'étale à la saisie (tout, ou X F par mois) et se date dans le passé (31 jours au plus) ; la commission sur l'**encaissé**, moins l'argent rendu ; l'ITS saisi à la main, pas de barème — codé le 28/10 |
| D41 | **la paie suit l'emploi et fige ses conditions** : seulement les jours d'emploi de la période ; prorata en entiers sur les jours du mois, un jour non marqué compte présent ; salaire au mois sur un mois civil ; la rectificative reprend les conditions figées de la fiche ; jours figés après validation ; trop-versé → avance ; commission nette des retours ; montants masqués partout sans droit de paie ; « 15.000 » = 15 000 F |
| D40 | **la fenêtre « Gescom Serveur »** (la coque de D25) et son panneau **Réseau** — port 40000–40100 et écoute changés par le patron, depuis le poste du serveur seulement, appliqués par le serveur lui-même — et la **recherche automatique** des caisses (UDP 40000, rien de la boutique) |
| D39 | **le serveur écoute de 40000 à 40100** (40000 par défaut, 7300 abandonné) : la CSP des deux fenêtres énumère ces ports et rien d'autre ; sur le poste qui garde la base, si 40000 est pris, le serveur local prend le suivant libre et `poste.json` le retient ; installeur et pare-feu suivent la plage |
| D38 | **des exercices comme dans Ciel** : dates libres (juillet → juin se donne), plusieurs années (**5 au plus**), et le dernier exercice ouvert **se coupe** en plein milieu — le suivant s'ouvre le lendemain, au moins jusqu'à l'ancienne fin ; on ne **clôt** qu'un exercice **terminé**, dans l'ordre ; D21 tient (pas de trou, refus hors dates) |
| D36 | **un article peut ne pas suivre son stock** (`article.gere_en_stock`) : il se vend normalement, jamais à découvert, hors des écrans de stock (Stock, inventaire, alertes, valeur), transfert refusé ; ses mouvements s'écrivent quand même ; cesser de suivre est tracé, reprendre exige un comptage par magasin |
| D37 | **le menu se règle par dossier** (Paramètres → Menu, patron) : cacher n'est qu'un affichage — aucune donnée, aucune règle, aucune trace ne change ; Tableau de bord, Ventes, Caisse, Paramètres toujours visibles ; « Boutique simple » / « Complet » |
| D35 | **chaque vente sans nom a sa fiche « passage »** (code `PAS-000123`, réservé dans la transaction) : hors des listes et des chiffres, payée en entier à la vente (ni crédit, ni acompte, ni avoir), « Passer en client ordinaire » garde l'historique ; une facture garde le nom écrit à son émission |
| D34 | le **suivi client** s'appuie sur la fiche client de Gescom : échanges, rappels, prospects, fiche 360 — pas de second fichier — [PLAN-EQUIPE.md](PLAN-EQUIPE.md) |
| D33 | **cotisations facultatives, jamais devinées** : lignes de réglage du dossier, vides par défaut, seulement pour les personnes déclarées |
| D32 | **les avances d'abord** : rattachées à la personne, retenues d'office sur la fiche suivante ; **hors caisse** (révisé le 24/09) |
| D31 | **la fiche de paie se stocke** (un document remis) : brouillon → validée (figée, numérotée) → payée ; une erreur = une rectificative. **Révisé le 24/09** : la paie est indépendante de la caisse (ni session exigée, ni mouvement), son coût se lit dans Rapports → CA mensuel |
| D30 | **une personne, pas un contrat** : nom, ce qu'elle fait, comment elle est payée (au mois, à la journée, à la commission, à la tâche, rien de fixe) ; tout le reste facultatif |
| D29 | **Équipe vit dans le même dépôt** : `equipe.html`, `src/equipe/`, `src-tauri/equipe/`, modules `personnel`/`paie`/`crm` en version `Base` seule (exception écrite à la règle 2) |
| D28 | **Gescom Équipe est une seconde fenêtre qui ne parle qu'au serveur** : aucune base à elle ; mêmes comptes, droits, dossiers ; le monoposte lance le serveur sur sa machine (D22) |
| D27 | **le serveur juge la saisie** : pas de mode « avoir » sans avoir consommé, montant > 0, quantité > 0, prix ≥ 0, remise 0–100 — règles dans `coeur/saisie.rs`, les deux versions |
| D26 | **l'auteur d'un geste est l'utilisateur de la session**, posé par le serveur sur le fil de la requête (`noyau::auteur`) — plus le premier compte du rôle |
| D25 | **le serveur gagne une fenêtre** : une coque Tauri fine qui affiche la console existante — pas une interface reconstruite |
| D24 | **deux rôles, un seul produit** : simple (monoposte, existe déjà) ou complet (serveur + plusieurs postes/dossiers), choisis **à l'installation**, jamais devinés en cours de route — **révisé le 25/10/2026** : le rôle se demande au premier démarrage de la fenêtre (« garde la base » / « caisse d'un autre poste ») ; le serveur du raccourci s'efface sur une caisse |
| D23 | le **plan comptable SYSCOHADA** en base, les opérations affectées en réglage, les journaux lus et exportés — rien de stocké ; la comptabilité complète après |
| D22 | **SQLite reste** ; plusieurs dossiers demandent **le serveur**, pas PostgreSQL — le serveur sert tout par `Base` sur les deux moteurs, la fenêtre monoposte garde un dossier (révise D11 et D13) — **révisé le 25/10/2026** : la fenêtre n'ouvre jamais de base ; le poste qui garde la base lance son serveur SQLite et s'y branche sur 127.0.0.1 |
| D21 | les **dates de travail** d'un dossier se donnent à sa création et se prolongent ; une écriture hors dates est refusée en disant quoi faire |
| D20 | la v3 se fait dans l'ordre A (pièces simplifiées), B (journal), C (droits), D (dossiers), E (plan comptable) — [PLAN-V3.md](PLAN-V3.md) |
| D19 | cinq permissions de **lecture** (prix d'achat, rapports, soldes, historique, autres caisses) ; `employe` n'en porte aucune |
| D18 | trois signatures au plus par genre de document, libellé + image facultative (cachet) |
| D17 | **l'atelier de modèles part** : un seul générateur, mise en page fixe par genre, réglages en cases ; `modele_document` et `image_document` supprimées — révoque les décisions de l'atelier des 17–18/09 |
| D16 | le bon de livraison partiel reste un document à quantité pleine ; seul le suivi (et le stock) connaît le partiel |
| D15 | un retour rend l'argent en argent et l'avoir en avoir ; ce qui a été payé avec un avoir ne devient jamais des espèces |
| D14 | un chèque rejeté se contre-passe (paiement négatif + sortie de caisse), sans exiger une caisse ouverte |
| D13 | le dossier (v3) se choisit **à la connexion**, mémorisé **par personne** côté serveur ; en changer, c'est se déconnecter ; plusieurs dossiers ~~demandent PostgreSQL~~ **demandent le serveur** (D22, 21/09) — **dormante** : la v3 n'est pas commencée, un seul dossier = comportement d'avant |

Aucune case n'attend de réponse.

---

## D12 — Le serveur tourne en service Windows, installé à part

Jusqu'ici, `gescom-serveur.exe` partait au démarrage de la **session**
de l'utilisateur, posé par l'installeur de la fenêtre (droits d'un
utilisateur, pas d'administrateur). Un poste redémarré sans session
ouverte : pas de serveur, et cinq caisses qui disent « injoignable ».

**Décision : un installeur du serveur à part**, `Gescom-Serveur_x.y.z_
x64-setup.exe`, qui demande les droits administrateur et fait ce que
la fenêtre ne pouvait pas — poser un **service** (`sc create`, démarrage
automatique, relance sur incident), ouvrir le **pare-feu** sur le port,
enregistrer le **certificat**. La configuration (base, port) vit dans
`%ProgramData%\Gescom\serveur.json`, le journal à côté : un service n'a
pas de console. `sc stop` / `sc start` pour l'arrêter et le relancer.

Sans crate d'enveloppe : quatre appels Win32 (`windows-sys`), dans
`serveur/src/service.rs`. L'arrêt est propre — l'écouteur est non
bloquant et regarde un drapeau — et révoque les sessions.

---

## D13 — Le dossier se choisit à la connexion (v3)

Ce que le plan multi-société avait tranché (décision 3), branché le
19/09/2026 : `/connexion` rend la liste des dossiers ouverts ; un seul,
il s'ouvre tout seul ; plusieurs, celui demandé, sinon celui
**mémorisé pour cette personne**, sinon la session s'ouvre **sans
dossier** et seule `choisir_dossier` passe — une fois. Le serveur pose
le dossier de la session sur la `Base` avant chaque commande portée.
Sur une base fichier, les commandes `Connection` ne servent que le
dossier d'origine : un second dossier y est **refusé** (création comme
connexion), pas servi de travers.

---

## D14 — Un chèque rejeté se contre-passe, sans caisse ouverte

Avant : rejeter un chèque **supprimait** le paiement et son mouvement de
caisse, comme s'ils n'avaient jamais existé. Le journal de caisse du
jour de l'encaissement ne bouclait plus, et rien ne disait qu'un chèque
avait été reçu puis refusé.

**Décision (20/09/2026) : un rejet écrit l'inverse, il n'efface pas.**
Un `paiement` négatif (`origine = 'rejet_cheque'`, `annule_paiement_id`
vers l'encaissement) rouvre la créance ; une **sortie de caisse**
`cheque_rejete` du même montant, en moyen `cheque`, défait l'entrée.
L'historique dit les deux.

**Le rejet n'exige pas de caisse ouverte.** La règle « l'argent sort du
tiroir → caisse ouverte » vaut pour les espèces ; un chèque refusé par
la banque n'a jamais été dans le tiroir, et la nouvelle arrive quand
elle arrive — souvent des jours après, à un moment où la caisse est
close. La sortie se rattache à la session ouverte si elle existe, sinon
à celle qui a reçu le chèque, pour que le journal reste lisible.

---

## D15 — L'argent revient en argent, l'avoir en avoir

Un retour ne rend jamais plus que ce que le client a versé (D33). Le
plafond ne comptait que l'argent : les paiements par avoir en étaient
exclus, « pas d'argent reçu ». Vrai — mais un avoir consommé est un
crédit dépensé. Le client qui achetait avec son avoir puis rendait la
marchandise se retrouvait sans rien : ni espèces (jamais versées), ni
avoir (consommé). Le montant partait dans le journal en « non
attribuable ».

**Décision (20/09/2026) : chaque part revient sous sa forme.** La part
payée en argent revient en argent (ou en avoir si le client le
préfère) ; la part payée avec un avoir **revient toujours en avoir**,
même si le client demande un remboursement — un avoir n'a jamais été
de l'argent, on ne le convertit pas au tiroir. Le vendeur voit à
l'écran combien rendre en espèces et combien part en avoir. Sur un
échange, le reliquat demandé en espèces est borné de la même façon.

La règle est pure (`coeur::calcul::repartir_retour`) : espèces,
avoir, non attribuable — ce dernier reste signalé, jamais rendu.

---

## D16 — Le bon de livraison partiel reste un document à quantité pleine

Le suivi d'une livraison (non livré / partiel / livré) est exact et
gouverne le stock (K11) : c'est lui qui répond à « payé, pas livré ».
Le DOCUMENT imprimé, lui, copie toutes les lignes de la commande à
quantité pleine, même quand la livraison réelle est partielle.

**Décision (21/09/2026, à la clôture de la v2) : on laisse tel quel.**
Ce qui compte pour la gestion — le stock, la créance, le statut — est
juste. Le document qui suit le camion resterait à corriger un jour,
mais rien n'y oblige avant que le terrain le demande : un BL partiel
imprimé à quantité pleine se corrige à la main sur la copie papier, ce
qui est déjà la pratique boutique avant Gescom. Reste noté dans la
dette connue, pas dans le chemin critique.

---

## D17 — L'atelier de modèles part

L'atelier de septembre (blocs, glisser-déposer, flottants, export et
import, images posées — 4 700 lignes) a coûté un retour du terrain
par jour depuis le 16/09. Le propriétaire veut **simple** : un en-tête
et un pied qu'on téléverse, des signatures qu'on règle, et une facture
qui sort toujours pareille.

**Décision (21/09/2026) : un seul générateur, une mise en page fixe
par genre, quelques cases à cocher.** L'atelier, `lib/modeles/*`, les
tables `modele_document` et `image_document` et leurs commandes sont
retirés par la v3 (migration qui supprime, rien à reprendre : aucun
modèle en production). Pas de « mode avancé » caché : du code que
personne ne maintient casse au premier changement de TVA sans qu'on
le voie. Les décisions prises pour l'atelier les 17 et 18 septembre
(blocs flottants, images posées, export depuis une caisse) sont
révoquées par celle-ci. D8 (les images voyagent par leur contenu)
reste : c'est ainsi que l'en-tête, le pied et les cachets arrivent au
serveur. → [PLAN-V3.md](PLAN-V3.md) § 2.

## D18 — Trois signatures, avec image

Par genre de document, de zéro à **trois** emplacements de signature,
chacun avec son libellé (« Le client », « Pour la société », « Reçu
par ») et **une image facultative** — le cachet de la société, une
signature scannée — imprimée au-dessus du trait. C'est ce que les
« images posées » de l'atelier servaient vraiment à faire. Stockées
en JSON dans `parametres_societe.signatures`. (21/09/2026)

## D19 — Cinq permissions de lecture, et l'employé ne voit pas les prix d'achat

Les lectures n'étaient pas filtrées, et c'était une décision. Elle
change, **sans** créer une permission `:lire` par commande : cinq
seulement, celles qu'un patron veut vraiment cacher — `achats:lire_prix`
(prix d'achat, marges, valeur du stock), `rapports:lire`,
`tiers:lire_solde`, `journal:lire`, `caisse:lire_autres`. Sans la
permission, la commande rend la donnée **sans le champ** (`null`,
jamais un zéro qui ressemble à une valeur) ou refuse. Le rôle
`employe` — celui des vendeurs, le plus répandu — **n'en porte
aucune** ; le patron rend un droit à une personne par le sur-mesure.
(21/09/2026) → [PLAN-V3.md](PLAN-V3.md) § 4.

## D20 — L'ordre de la v3 : A, B, C, D, E

Pièces simplifiées d'abord (ce qui se voit tous les jours), le journal
ensuite (pour corriger le reste avec des traces), les droits, puis les
dossiers (un seul commerce tourne), puis le plan comptable, qui lit
tout ce que les autres écrivent. (21/09/2026)

## D21 — Les dates de travail se donnent à la création du dossier

À la création, le dossier posait d'office l'année civile comme
premier exercice. Désormais on **donne** les dates de travail
(proposées à l'année civile), et elles se **prolongent** — la commande
existe. Une écriture hors dates est refusée par le garde-fou, avec le
remède dans le message (prolonger, ou ouvrir l'exercice suivant). Un
dossier n'a jamais de trou entre deux exercices. (21/09/2026) →
[PLAN-V3.md](PLAN-V3.md) § 5.

## D22 — SQLite reste ; plusieurs dossiers demandent le serveur, pas PostgreSQL

Un commerçant seul, une machine, n'a pas à installer PostgreSQL. Les
deux moteurs restent de plein droit. Ce que le multi-dossier demande,
c'est **le serveur** — qui peut tourner sur la même machine, sur la
même base SQLite — parce que la fenêtre monoposte parle à la base par
ses façades `Connection`, qui ne connaissent qu'un dossier. Le serveur,
lui, sert **tout par `Base`** sur les deux moteurs : les 202 commandes
y sont portées et les scénarios `*_base.rs` tournent sur SQLite par
défaut — le chemin le plus testé. Son chemin `conn` sur SQLite (D11)
part ; D13 est révisée sur un mot. Le déclencheur de stock SQLite
multi-dossier se corrige avant. (21/09/2026)

## D23 — Le plan comptable comme fondation : SYSCOHADA en base, journaux lus, rien de stocké

Le Mali est dans l'OHADA. La v3 pose le plan SYSCOHADA révisé en base
(commun, sous-comptes par dossier), l'affectation de chaque type
d'opération de Gescom à ses comptes (réglage, défauts livrés), et les
journaux — ventes, achats, caisse, règlements — **générés à la
lecture** et exportés en CSV pour le comptable. **Aucune écriture
n'est stockée** : ce serait une seconde vérité à côté de la vente,
et les deux finiraient par se contredire. Balance, bilan, OD,
lettrage, TVA : après, sur ce sol, sans rien refaire. (21/09/2026)

## D24 — Deux rôles, un seul produit, un choix qui ne se devine jamais

Le propriétaire vend à deux profils : le commerçant seul, une machine,
qui ne branchera jamais de deuxième caisse ; et celui qui en a
plusieurs, ou plusieurs boutiques. Aujourd'hui ce sont deux produits
distincts dans le discours (« v1 ou v2 ») — **v3 doit jouer les deux
rôles dans le même produit**.

**Ce qui existe déjà, vérifié dans le code** : le réglage `monoposte` /
`poste` ([reseau.rs](../../src-tauri/src/reseau.rs)), persisté dans
`poste.json`, lu une fois, jamais deviné — « une installation
existante qui se met à jour ne change pas de mode toute seule un
matin ». En `monoposte` la fenêtre ouvre sa base SQLite locale, aucun
réseau ; en `poste` elle ne parle qu'au serveur, sans repli silencieux
(la correction de septembre 2026 sur le bug du cache vidé). Les deux
rôles jouent donc déjà dans le même exécutable.

**Ce que D24 ajoute** : le choix se fait **à l'installation** — un
écran « Une seule caisse » / « Plusieurs caisses ou boutiques » qui
écrit `poste.json` une fois pour toutes — plutôt qu'un réglage
découvert après coup dans Paramètres → Réseau. Changer de rôle plus
tard reste possible, mais c'est un geste volontaire, comme migrer une
base (PLAN-MULTISOCIETE), jamais une bascule automatique. Le rôle
« complet » embarque le multi-dossier (D13/D22, chantier D) ; le rôle
« simple » reste à un seul dossier, invisible à l'écran.

**Ce qu'on ne fait pas** : reconstruire l'architecture. Le mécanisme
existe et est éprouvé ; D24 le rend explicite au bon moment, sans rien
casser de ce qui tourne. (21/09/2026) → [PLAN-V3.md](PLAN-V3.md) § 6.

## D25 — Le serveur gagne une fenêtre

Le serveur n'a aujourd'hui qu'une console web
([console.rs](../../src-tauri/serveur/src/console.rs), déjà construite
et testée) et le service Windows invisible (D12). Pour le rôle
« complet » d'un produit qu'on vend, quelqu'un doit pouvoir double-
cliquer une icône et voir un tableau de bord — pas ouvrir un navigateur
sur `localhost:7300`, pas taper `sc start`.

**Décision : une coque, pas une reconstruction.** Une application Tauri
fine qui affiche la **même page** que la console web (le HTML ne
change pas, le format des données non plus) — pour que rien ne soit
maintenu en double. Le service Windows (D12) reste disponible pour qui
préfère l'invisible-au-démarrage ; la fenêtre est la façon normale d'y
toucher. (21/09/2026) → [PLAN-V3.md](PLAN-V3.md) § 6.

## D26 — L'auteur d'un geste est l'utilisateur de la session

**Le défaut (revue du 23/09/2026).** Le serveur connaissait
l'utilisateur de la session (`Appelant.utilisateur_id`) mais ne passait
au noyau que son **rôle** ; le noyau retrouvait l'auteur par
`SELECT … WHERE r.nom = ? LIMIT 1` (`id_utilisateur_par_role*`), ou
pire par « le premier compte actif » (`id_utilisateur_courant*`). Deux
caissiers du même rôle : toutes les ventes, remises, règlements et
ouvertures de caisse signés par le premier. L'écart de clôture et
l'antidatage n'étaient imputables à personne — c'est tout ce que D46
(v1) et `pieces:antidater` cherchent à empêcher.

**Décision.** Le serveur pose l'utilisateur de la session sur le fil
de la requête (`noyau::auteur::poser`, une garde qui le retire en
tombant) avant chaque commande — `/rpc`, `/sauvegarde`, `/entretien`.
Les cinq aides d'auteur (`argent::id_utilisateur_par_role[_sur]`,
`argent::id_utilisateur_courant[_pub|_sur]`, `comptoir::auteur_courant`)
le lisent **en premier**. Une centaine d'appels corrigés sans toucher
une signature : le serveur sert chaque requête sur son propre fil.

**Ce qu'on ne fait pas** : passer l'identifiant en argument à ~200
fonctions (deux versions chacune) dans ce correctif. À faire quand une
signature bouge de toute façon (v3, chantier C — droits) ; le rôle ne
sert alors plus qu'au repli. Hors serveur (fenêtre monoposte v1,
tâches du serveur sans session), rien n'est posé : l'ancien repli
s'applique, et la v1 ne bouge plus.

Garde : `revue_v2_base::deux_caissiers_du_meme_role_signent_chacun_leur_vente`,
et `serveur/tests/routes.rs::deux_comptes_du_meme_role_signent_chacun_leur_vente`
qui échoue si on retire la garde d'`api.rs`.

## D27 — Le serveur juge la saisie, pas l'écran

**Le défaut (revue du 23/09/2026).** Trois gestes n'étaient gardés que
par l'écran, alors qu'une commande du serveur s'appelle sans lui :

- `regler_creance` en mode `"avoir"` : la créance passait « payée »
  **sans qu'aucun avoir soit consommé**, ni argent en caisse ;
- `enregistrer_paiement` (plus appelée par l'écran, encore servie avec
  `paiements:creer`) : montant **négatif** accepté — une « entrée » de
  caisse négative —, aucun plafond au reste, `peut_regler` ignoré ;
- `creer_vente` à **quantité négative** : le stock remontait, la vente
  passait « payée », sans retour ni avoir. Même trou dans la réception
  (`enregistrer_achat`) et les pièces (`creer_piece*`, `modifier_piece`) ;
- `regler_dette_fournisseur` : montant négatif accepté — une sortie de
  caisse négative, de l'argent qui « apparaît » dans le tiroir.

**Décision.** Les règles sont dans
[coeur/saisie.rs](../src-tauri/noyau/src/coeur/saisie.rs), pures et
testées, et appelées par les deux versions :
`verifier_mode_encaissement` (`especes`, `orange_money`, `moov_money`,
`cheque`, `virement` — **`avoir` n'est pas un mode** : un avoir se
consomme, il ne se déclare pas), `verifier_montant` (> 0),
`verifier_ligne` (quantité et facteur > 0 et finis, prix ≥ 0),
`verifier_remise_pct` (0 à 100). `enregistrer_paiement[_sur_base]`
devient une enveloppe de `regler_creance_datee[_sur_base]` : une seule
porte d'encaissement, une seule série de gardes. Le sens du stock est
porté par le **geste** (vente, retour, réception), jamais par le signe
d'une quantité. Une pièce sans ligne reste permise (avoir accordé, K7).

Au passage, `regler_creance_datee` (version `Connection`, celle du
serveur sur fichier SQLite) écrit désormais paiement, statut, pièce,
caisse et journal **dans une transaction** (règle 4) ; l'écriture en
caisse n'est plus ignorée en cas d'échec.

## D22 et D24 révisés (25/10/2026) — la fenêtre ne garde jamais de base ; le rôle du poste se demande

**Ce qui était faux.** D22 et D24 (21/09) affirmaient, « vérifié dans le
code », qu'en `monoposte` la fenêtre ouvre sa base SQLite locale par ses
façades `Connection`. Depuis le 11/09 (commit `1da32c3`, « le client ne
parle qu'au serveur ») ce n'était plus vrai : en `monoposte`, la fenêtre
affichait « Brancher ce poste » et `appeler` refusait sans serveur. Toute
la v3 a ensuite été construite côté serveur : **73 commandes** (réglages
des documents, Historique, droits, dossiers, exercices, plan comptable,
paie, suivi client) n'existent pas dans la fenêtre seule. Constaté par le
banc d'écran le 25/10.

**Décision du propriétaire** (25/10) : « je veux seulement que v3
travaille en mono et multiposte ». Retenu, sur proposition de
l'assistant :

1. **La fenêtre ne parle jamais qu'au serveur**, dans les deux rôles —
   un seul chemin, celui qui a fermé la panne du cache vidé.
2. **`monoposte` = ce poste garde la base** (une seule caisse, ou le
   poste principal) : la fenêtre se branche toute seule sur
   `127.0.0.1:7300` ; s'il ne répond pas, elle lance le
   `gescom-serveur.exe` livré à côté d'elle (`reseau.rs`,
   `demarrer_serveur_local`), mêmes réglages que le raccourci, sans
   fenêtre noire, et ne l'arrête pas en se fermant (la sauvegarde
   automatique et Gescom Équipe en ont besoin). Rien à saisir.
3. S'il ne démarre pas : un écran qui le dit, avec la raison,
   « Réessayer » et « Ce poste est une caisse d'un autre poste » —
   jamais un écran de connexion qui échouerait.
4. **`poste` = la caisse d'un autre poste** : inchangé (adresse saisie,
   essayée avant d'être enregistrée). Une caisse ne lance jamais de
   serveur.
5. **Le rôle se demande au premier démarrage** (`poste.json` neuf ou
   illisible → `a_choisir`) : deviner « monoposte » faisait d'une caisse
   fraîchement installée un poste principal avec une base vide. Une
   installation existante garde son mode. C'est l'écran que D24
   prévoyait, fait dans la fenêtre (l'installeur n'a pas les droits
   administrateur).
6. **Le serveur du raccourci de démarrage s'efface sur une caisse**
   (`serveur/src/role_poste.rs`) : lancé sans `--base`, il lit
   `poste.json` et s'arrête si ce poste est la caisse d'une **autre**
   machine. Dans le doute il tourne : `poste` sur `127.0.0.1` (le
   réglage du poste principal entre le 11/09 et le 25/10), une adresse
   de cette machine, un nom qu'on ne sait pas résoudre. Le service
   Windows (D12), les tests et le banc passent `--base`.
7. **Changer de rôle reste un geste volontaire** : Paramètres → Réseau
   (« Ce poste garde la base », avec confirmation : les ventes du poste
   principal ne s'y trouvent pas ; « En faire une caisse d'un autre
   poste »), et le lien de retour sur l'écran de branchement.
8. En build de débogage, la fenêtre ne lance de serveur que si
   `GESCOM_DONNEES` est posé (et alors sur ce dossier) : un essai
   n'ouvre jamais la base du propriétaire.

**Ce qui reste.** La fenêtre ouvre encore un `gescom.db` local à son
démarrage (`lib.rs`) — le même fichier que la base par défaut du serveur,
sans danger en WAL — et ses façades `Connection` ne servent plus à
l'écran : leur retrait est le grand nettoyage annoncé dans ALERTES.md.

## D35 — Chaque vente sans nom a sa fiche « passage » (25/10/2026)

**Le constat.** Toutes les ventes sans nom allaient au client unique
« Comptant » (`est_generique = 1`). Le serveur lui refusait le crédit
(D40) et l'avoir, mais **pas une vente « comptant » payée en partie ou
pas du tout** (`argent.rs`, `a_encaisser = min(montant_paye, …)`), ni
une facture à crédit validée depuis Pièces (`valider_facture`) : la
marchandise sortait, rien n'entrait, et la dette, au nom de
« Comptant », n'apparaissait dans aucune relance ni aucun rapport (ils
filtrent `est_generique = 0`). L'écran envoyait toujours le total — mais
le serveur juge la saisie (D27), l'écran ne protège rien.

**La proposition du propriétaire** : un code client de passage
incrémenté, traité comme un client ordinaire, crédit bloqué, et un
passage vers client ordinaire. Retenue avec ces garde-fous (proposés
par l'assistant, acceptés le 25/10/2026) :

1. **Une fiche par vente sans nom.** Quand une vente ou une facture
   arrive au « Comptant », le serveur crée dans la MÊME transaction une
   fiche « Client de passage », code `PAS-000123` (préfixe du dossier
   comme les autres codes), numéro réservé au compteur
   (`compteur_piece`, clé `PAS`) — pas de doublon à deux caisses.
   La fiche est `est_generique = 1`, `statut = 'passage'`.
2. **Hors des listes et des chiffres.** `est_generique = 1` la fait
   sortir d'office de la liste des clients, des relances, des rapports
   de créances et de « meilleurs clients » : ces lectures filtrent déjà
   `est_generique = 0`, aucune à oublier. Un filtre « Passages »
   (Clients) la retrouve par son code ou le numéro de sa facture.
3. **Payée en entier à la vente.** Règle pure
   `coeur::saisie::verifier_vente_passage` : pour un client de passage
   (le « Comptant » ou une fiche passage), pas de crédit, et
   l'encaissement couvre le total — sinon refus AVANT d'écrire, dans
   les deux versions de `creer_vente` et de `valider_facture`. Les
   retours restent remboursement ou échange (déjà en place : la fiche
   est `est_generique`).
4. **« Passer en client ordinaire »** (`passage::promouvoir_sur`,
   permission `clients:modifier`) : nom obligatoire, téléphone
   facultatif ; la fiche devient `est_generique = 0`,
   `statut = 'client'`, garde son code et ses achats ; geste tracé au
   journal (Historique). Une seule porte : `modifier_client` refuse
   toujours une fiche générique.
5. **Une facture garde le nom écrit à son émission.** Une pièce ne
   portait que `tiers_id` : renommer un client changeait le nom des
   factures déjà émises à la réimpression (OHADA). Colonne
   `piece_commerciale.tiers_nom` : avant tout changement de nom
   (promotion, `modifier_client`), le nom en cours est figé sur les
   pièces de ce client qui n'en ont pas encore ; la lecture d'une pièce
   à imprimer rend `COALESCE(tiers_nom, nom du client)`. Figer au
   renommage revient à figer à l'émission : jusque-là, les deux noms
   sont les mêmes.
6. **Les ventes passées ne bougent pas.** Ce qui est au « Comptant » y
   reste ; le « Comptant » reste la porte de l'écran (« client de
   passage » au comptoir, rien à saisir) — c'est le serveur qui
   remplace, vente par vente, par une fiche neuve.
   `lire_client_generique` rend toujours le « Comptant », jamais une
   fiche passage.
7. **Doublons** : une même personne passée trois fois a trois fiches ;
   rattacher ses autres tickets à la promotion viendra plus tard (noté,
   pas fait).

**Mise en œuvre.** `coeur/saisie.rs` (la règle, testée) ; nouveau
module `noyau/src/passage.rs` (créer la fiche — `&mut impl Acces` côté
`Base`, une version `rusqlite` pour les façades `Connection` —, lire
les passages, promouvoir, figer les noms) ; `creer_vente` et
`valider_facture`, deux versions chacune ; `lire_client_generique`,
`modifier_client` et `lire_donnees_piece`, deux versions ; colonne
`tiers_nom` dans `schema.sql`, `amorcage.rs` et `persistance/v2.rs` ;
serveur : `lire_passages`, `promouvoir_passage` ; écran Clients :
filtre « Passages » et « Passer en client ordinaire ». `lire_passages`
et `promouvoir_passage` n'ont que leur version `Base` : la fenêtre ne
passe plus par les façades `Connection` (D22 révisé), comme les
commandes de la v3. Tests : `noyau/tests/passage_base.rs` sur SQLite
et PostgreSQL (stock, caisse, créance après chaque geste, refus sans
écriture, deux ventes deux codes, promotion, nom figé, le détecteur),
et un parcours du banc.

## D37 — Le menu se règle par dossier (26/10/2026)

**Le besoin** (le propriétaire) : un petit commerçant n'a que faire de
Relances, Historique, Chèques… et se perd dans quinze entrées. Un onglet
de Paramètres pour régler ce que le menu montre.

**Retenu** (proposé par l'assistant, accepté le 26/10/2026) :

1. **Paramètres → Menu** : une case par entrée du menu, montrer ou
   cacher. Deux réglages tout faits : **« Boutique simple »** (Tableau de
   bord, Ventes, Achats, Stock, Clients, Caisse, Rapports) et
   **« Complet »** (tout).
2. **Toujours visibles, sans case** : Tableau de bord, Ventes, Caisse,
   Paramètres — sans Caisse on n'encaisse plus, sans Paramètres on ne
   réaffiche plus rien. La règle est pure (`coeur::menu`) : le serveur
   refuse de les cacher, quel que soit l'écran.
3. **Cacher n'est qu'un affichage.** Aucune donnée, aucune règle, aucune
   trace ne change : l'Historique continue d'enregistrer chaque geste
   même caché ; les créances restent suivies dans Clients si Relances
   est caché ; payer par chèque reste possible si Chèques est caché.
   Les liens d'un écran vers un autre (fiche client → Historique)
   restent valables. La palette (Ctrl K) suit le même réglage.
4. **Par dossier** : toutes les caisses d'un dossier voient le même
   menu ; chaque dossier a le sien (`config_app`, clé
   `menu_caches:<dossier>`).
5. **Le patron seul** (`parametres:modifier`) ; le changement est tracé
   (journal `menu_modifie`, l'Historique le dit).
6. **Les droits restent au-dessus** : une entrée paraît si la personne a
   le droit ET si elle n'est pas cachée.

**Mise en œuvre.** `coeur/menu.rs` (entrées, toujours visibles,
« Boutique simple », la validation, testés) ; `noyau/src/menu.rs`
(`lire_menu_sur`, `definir_menu_sur`, version `Base` seule comme les
réglages de la v3) ; serveur `lire_menu`, `definir_menu` ; écran
`lib/menu.ts`, `Layout` (menu et palette), onglet `OngletMenu`. Tests :
`noyau/tests/menu_base.rs` sur les deux moteurs, un parcours du banc.

## D36 — Un article peut ne pas suivre son stock (26/10/2026)

**Le besoin** (le propriétaire) : sachets, crédit de recharge,
livraison, coupe, réparation, vrac qu'on ne compte jamais. Aujourd'hui
leurs ventes font passer le stock en négatif, déclenchent des alertes et
encombrent l'écran Stock. La colonne `article.gere_en_stock` existait,
lue par les alertes et la valeur du stock, mais aucun écran ne la
réglait : elle valait toujours 1.

**Retenu** (proposé par l'assistant, accepté le 26/10/2026) :

1. **Une case « Suivre le stock »** (Paramètres → Articles), cochée par
   défaut ; la colonne existante, rien d'ajouté à la base.
2. **Un article non suivi se vend normalement** — chiffre d'affaires,
   caisse, factures inchangés — et n'est **jamais à découvert** : le
   drapeau `vente_a_decouvert` reste à 0 (deux versions de `creer_vente`
   et de `valider_facture`), la caisse n'annonce ni rupture ni découvert.
3. **Hors des écrans de stock** : écran Stock (filtre « Non suivis »
   pour le retrouver), inventaire (ajustement refusé), alertes de
   rupture et valeur du stock (déjà), **transfert refusé** — il n'y a
   rien à déplacer.
4. **Les mouvements s'écrivent quand même** (le stock reste la somme des
   mouvements) : on sait combien de sachets sont sortis ce mois-ci, et
   les trente endroits qui écrivent un mouvement ne bougent pas.
5. **Changer la case** (`changer_suivi_stock`, `parametres:modifier`,
   journal `suivi_stock_change`) :
   - **cesser de suivre** un article qui a du stock est permis ; la
     réponse dit combien d'unités sortent ainsi du stock et de sa
     valeur, l'écran le demande avant, l'Historique le note ;
   - **reprendre le suivi** exige un **comptage pour chaque magasin
     actif** du dossier (`coeur::stock::verifier_comptages`) : le stock
     repart de la quantité réelle (mouvement `ajustement`, motif « Reprise
     du suivi du stock »), jamais d'un chiffre faux. Tout dans une
     transaction.
6. **Achats et retours** inchangés : un achat se paie et se trace, un
   retour rembourse ou échange ; leurs mouvements s'écrivent sans se
   voir.

**Le risque nommé** : marquer « non suivi » un article qu'on vend
beaucoup pour ne plus voir ses manques. Garde-fous : la permission
réservée et la trace dans l'Historique.

**Mise en œuvre.** `coeur::stock::verifier_comptages` (testée) ;
`noyau/src/suivi_stock.rs` (`changer_suivi_stock_sur`, `est_suivi_sur` /
`est_suivi`) ; le découvert dans `creer_vente` et `valider_facture`, le
refus dans `enregistrer_transfert` et `enregistrer_ajustement_inventaire`
(deux versions chacun) ; `lire_stocks_pagines` (filtre `nonSuivis`),
`lire_articles_avec_unites` et `lire_articles_complets` disent
`gere_en_stock` ; écrans Articles, Stock, Ventes. Tests :
`noyau/tests/suivi_stock_base.rs` sur les deux moteurs, un parcours du
banc.

## D38 — Des exercices comme dans Ciel (27/10/2026)

**Le besoin** (le propriétaire) : une boutique dont l'année va de
juillet à juin ; une autre qui veut prolonger de plus de deux ans pour ne
pas y repenser ; et pouvoir, comme dans Ciel, arrêter l'exercice en
cours en plein milieu de l'année pour repartir sur un autre cycle. « On
suit la logique de Ciel si elle n'altère pas la nôtre. »

**Retenu** (proposé par l'assistant, accepté le 27/10/2026) :

1. **Dates libres** : un exercice commence n'importe quel jour (à la
   création du dossier ; le suivant, le lendemain du précédent).
2. **Plusieurs années, cinq au plus** (`coeur::fin_exercice::DUREE_MAX_ANS`) :
   une prolongation va au plus 5 ans après la fin prévue, un exercice
   ouvert ou créé dure au plus 5 ans. Une prolongation ne se raccourcit
   pas : une faute d'année (2062 pour 2026) bloquerait le dossier des
   dizaines d'années. L'écran propose +1/+2/+3 ans et dit l'écart en clair.
3. **Couper** (`couper_exercice`, `dossiers:gerer`) : le dernier
   exercice ouvert s'arrête au jour choisi, le suivant s'ouvre le
   lendemain dans la même transaction, **au moins jusqu'à l'ancienne
   fin** (par défaut un an). Journal `exercice_coupe` (avec l'ancienne
   fin) et `exercice_ouvert`.

4. **Clore, seulement un exercice terminé, et dans l'ordre**
   (`juger_cloture`, ajouté le même jour — « on force l'utilisateur à
   éviter les incohérences ») : sa fin, prolongation comprise, est
   passée à l'horloge du serveur, et aucun exercice plus ancien n'est
   encore ouvert. Clore celui qu'on vit arrêtait toutes les ventes
   sur-le-champ, sans remède (le suivant ne commence qu'après sa fin) ;
   pour s'arrêter plus tôt : couper, puis clore la partie terminée.

**Ce qui ne change pas de la nôtre** : D21 — pas de trou, refus hors
dates en disant quoi faire ; un exercice clos ne se rouvre, ne se
prolonge ni ne se coupe ; on ne coupe pas un exercice qui a déjà un
suivant (trou ou chevauchement) ; rien de ce qui s'écrivait la veille
n'est refusé le lendemain. Aucune écriture ne porte son exercice (elles
s'y rangent par leur date) : couper ne déplace aucune donnée, les
rapports vont par dates.

**Ce qu'on ne prend pas** : rouvrir un exercice clos ; raccourcir sans
ouvrir la suite. **Le risque nommé** : la numérotation suit l'année
civile (`FAC-2026-…`), pas l'exercice — un exercice juillet → juin
change de série au 1er janvier. La suite reste continue et
chronologique ; numéroter par exercice serait un autre chantier.

**Mise en œuvre.** `dossiers::juger_coupe` (pure, testée),
`couper_exercice_sur`, plafond dans `dates_de_travail` et
`prolonger_exercice_sur` ; écran `ExercicesDossier.tsx` (bouton Couper
sur le dernier exercice, phrase en clair). Tests :
`noyau/tests/exercice_coupe_base.rs` et `fin_exercice_base.rs` sur les
deux moteurs et sous le compte limité.

## D39 — Le serveur écoute de 40000 à 40100 (27/10/2026)

**Le besoin.** La fenêtre parle au serveur par `fetch`, mais sa CSP
(`connect-src`) ne l'y autorisait pas : en build livré, risque de ne
joindre personne (ALERTES, lot A). Ouvrir tout `http:` a été refusé par
le contrôle de sécurité ; le propriétaire a d'abord choisi le seul port
7300, puis : « prends un autre port dans une plage de 40000 à 40100 ».

**Retenu** (choix du propriétaire, 27/10/2026) :

1. **40000 par défaut**, plage **40000–40100** (`protocole::PORT_DEFAUT`,
   `PORT_MAX`, `port_dans_la_plage`, `adresse_joignable`). **7300 est
   abandonné** : rien n'était livré.
2. **La CSP des deux fenêtres énumère les 101 ports**, et rien d'autre
   (une CSP ne connaît pas les plages). `noyau/tests/plage_de_ports.rs`
   vérifie que les deux `tauri.conf.json` et la copie de Gescom Équipe
   suivent `protocole`.
3. **Repli sur le poste qui garde la base** : si 40000 est pris par un
   autre programme, le serveur local prend le suivant libre de la plage,
   et `poste.json` le retient (`reseau::demarrer_serveur_local`). Un
   serveur Gescom qui répond déjà sur la machine est repris tel quel —
   jamais deux serveurs sur la même base. On ne sonde pas toute la plage
   d'avance : sous Windows, une connexion refusée sur 127.0.0.1 peut
   prendre deux secondes.
4. **Refuser plutôt que faire semblant** : la fenêtre refuse d'enregistrer
   une adresse de caisse hors de la plage ; une caisse encore réglée en
   7300 redemande son rôle une fois ; l'installeur du serveur refuse un
   port hors de la plage ; le serveur lancé hors de la plage tourne mais
   l'écrit en avertissement au journal technique (essais, console).
5. **Le pare-feu ouvre toute la plage** (`outils/parefeu.ps1`,
   l'installeur) : un poste principal rabattu sur 40001 reste joignable
   par les caisses.

**Pas pris** : `http:` / `https:` sans port (refusé) ; un port libre au
hasard (la CSP est figée au build).

## D40 — La fenêtre « Gescom Serveur », son panneau Réseau, la recherche automatique (27/10/2026)

**Le besoin** (le propriétaire) : « une interface graphique dédiée à mon
serveur, comme sur Ciel », pour l'IP et le port ; puis, ayant appris que
Ciel laisse le client désigner le serveur par son nom, la recherche
automatique (« Rechercher le serveur »).

**Retenu** (proposé, accepté le 27/10/2026) :

1. **La coque de D25, enfin construite** : `src-tauri/serveur-fenetre/`
   (`ml.gescom.serveur`), sans base ni noyau. Elle lit le port dans
   `serveur.json` (sinon 40000), affiche la console servie par le
   serveur — la même page que dans le navigateur, rien en double — et,
   s'il ne répond pas, une page locale « Le serveur ne tourne pas » avec
   « Démarrer le service » (accord administrateur) et « Réessayer ».
   L'installeur du serveur la pose au menu Démarrer.
2. **Le panneau Réseau dans la console** : nom du poste, cartes et IP
   (fixe ou donnée par la box, qui avertit et conseille le nom), port,
   écoute, ce qu'on tape sur une caisse (le nom d'abord), pare-feu TCP
   et UDP, postes connectés. **Changer** le port (40000–40100) ou
   l'écoute : `parametres:modifier`, **seulement depuis le poste du
   serveur** (127.0.0.1 / ::1), jamais sur un serveur lancé avec
   `--port`/`--hote` (le monoposte de D39 : géré par Gescom). Règle pure
   `coeur/reseau_serveur.rs`.
3. **Le serveur applique lui-même** : il essaie le nouveau port, réécrit
   `serveur.json` en gardant le reste (fichier temporaire puis renommage),
   écrit `reseau_serveur_modifie` à l'Historique (tout ou rien), répond,
   puis redémarre — en service, en sortant en échec pour la relance de
   D12 ; lancé à la main, en se relançant avec les mêmes arguments.
4. **La recherche automatique** : le serveur répond en UDP sur 40000
   (`decouverte::PORT`, même quand son TCP est ailleurs dans la plage) à
   `{"q":"gescom","v":1}`, venu du réseau local, 20 fois par seconde au
   plus : « Gescom Serveur », le nom du poste, ses IPv4, son port, les
   versions — **rien de la boutique**. Côté caisse, `rechercher_serveurs`
   (diffusion, /24 du poste, 127.0.0.1 ; 2 s) et le bouton « Rechercher
   le serveur » (branchement, Paramètres → Réseau) : un clic remplit
   l'adresse, de préférence le nom du poste s'il mène bien à ce serveur.
   Le pare-feu ouvre UDP 40000 (Domaine et Privé).

**Précisions prises au passage** (le plus prudent) : un serveur lancé à
la main sans `--port`/`--hote` lit `port` et `hote` dans `serveur.json`
(sinon il reprendrait l'ancien port après un changement) ; en service,
`--hote` passe devant la clé du fichier ; un build de débogage n'écrit
`serveur.json` que si `GESCOM_SERVEUR_JSON` le désigne (les tests) ; la
fenêtre de caisse monoposte vérifie aussi le port du service de son poste
avant de lancer un serveur (jamais deux serveurs sur deux bases).

**Le risque nommé** : changer le port coupe les caisses jusqu'à ce
qu'elles retrouvent le serveur — l'écran le dit avant, avec le nombre de
postes connectés et « Rechercher le serveur ». **Pas vu en vrai** : la
fenêtre, l'accord administrateur, la relance par Windows, la diffusion
entre deux machines (TESTS-MANUELS, section K).

## D41 — La paie suit l'emploi et fige ses conditions (28/10/2026)

**Le constat** (relecture demandée par le propriétaire, 10 défauts
confirmés par des tests) : la paie ignorait les dates d'entrée et de
départ, comptait le prorata sur les jours *marqués*, laissait un
gestionnaire sans droit de paie effacer un salaire, reprenait le salaire
d'aujourd'hui dans une rectificative, perdait les jours marqués après une
validation, oubliait le trop-versé, commissionnait une vente rendue,
payait un salaire entier sur une quinzaine, montrait les montants dans
l'Historique ; et « 15.000 » tapé à l'écran faisait 15 F.

**Retenu** (quatre choix du propriétaire, les autres évidents) :

1. **L'emploi borne tout** : « à préparer » = employé au moins un jour de
   la période ; préparer hors de l'emploi est refusé ; le calcul se borne
   aux jours d'emploi, avec ou sans prorata ; un départ ne se date pas
   avant des jours déjà marqués ; un compte de vente repris ne commissionne
   le nouveau qu'à partir du lendemain du départ de l'ancien ; un retour
   après interruption devient la nouvelle entrée.
2. **Prorata** (choix : *un jour non marqué compte présent*) : salaire ×
   (jours d'emploi − absences − ½ par demi-journée) ÷ jours du mois, **en
   entiers** — plus aucun flottant sur l'argent de la paie.
3. **Le salaire au mois se paie sur un mois civil** ; une autre période
   est refusée (un journalier, lui, se paie à la quinzaine).
4. **La fiche fige ses conditions** (`fiche_paie.conditions` : salaire,
   tarif, commission, déclaré, cotisations) ; la rectificative les reprend
   (D31 : « ne change pas si on corrige un tarif le mois suivant ») ; une
   fiche plus ancienne se relit sur ses lignes.
5. **Valider avant la fin du mois est permis, puis les jours sont figés**
   (choix) : marquer un jour d'une fiche validée est refusé, sauf pendant
   une rectificative en brouillon.
6. **Le trop-versé devient une avance** (choix), créée dans la validation
   de la rectificative et retenue d'office (D32 ; `avance.trop_verse_fiche_id`).
7. **La commission se calcule nette des retours** (choix), à leur date ;
   l'échange ne se déduit pas (comme le CA, lot B ; il se déduit depuis
   D75, l'article pris étant vendu) ; jamais négative.
8. **Sans droit de paie**, la modification d'une fiche du personnel garde
   la rémunération ; les réponses et l'Historique masquent les montants.
9. **« 15.000 », « 15 000 », « 15,000 » valent 15 000 F** (`lib/montant.ts`,
   `MoneyInput`) ; le serveur borne les saisies (10⁹ F, 100 000 unités).

**Questions laissées ouvertes** (des décisions, pas des défauts) : la paie
et l'avance hors caisse (D31/D32 révisés) quand l'argent sort du tiroir ;
un maximum de retenue d'avance par mois ; l'avance datée du jour de la
saisie ; la commission sur des ventes à crédit jamais payées ; un barème
progressif (ITS) que D33 promet et que le code n'a pas. **Tranchées le
28/10/2026 : D42.**

## D42 — Le tiroir, l'avance étalée et datée, la commission sur l'encaissé (28/10/2026)

**Le besoin** : les cinq questions que D41 laissait ouvertes. Le
propriétaire les a tranchées le 28/10/2026, chacune dans le sens proposé.

**Retenu** :

1. **« Pris dans le tiroir »** (précise D31/D32 sans les renverser) : une
   avance ou un versement de salaire en espèces porte une case « pris dans
   le tiroir ». Cochée, la sortie de caisse s'écrit dans la même
   transaction (`mouvement_caisse_id`, colonne qui existait déjà), sur la
   caisse ouverte du dossier — fermée, refus `CAISSE_FERMEE` avant
   d'écrire (règle 4). Non cochée, hors caisse comme depuis le 24/09
   (Orange Money, Moov, virement, espèces du patron). La dépense de caisse
   « Salaire / main d'œuvre » ne sert plus pour le personnel suivi dans
   Équipe : le salaire serait compté deux fois (compte 661, paie et
   dépense).
2. **L'avance s'étale à la saisie** : « tout sur la prochaine paie » (par
   défaut, la règle d'avant) ou « X F par mois » — l'accord passé avec
   l'employé, écrit et imprimé. La fiche retient au plus la mensualité, et
   jamais plus que le net (le reste se reporte, comme avant). Pas de
   plafond de dossier.
3. **L'avance a une date choisie, bornée** : aujourd'hui par défaut ; une
   date passée est permise, jamais future, jamais avant l'entrée, au plus
   31 jours en arrière. Si la paie de cette période est déjà validée,
   l'écran dit qu'elle sera retenue sur la suivante. L'Historique garde le
   jour de la saisie.
4. **La commission se calcule sur l'encaissé** (remplace D41 point 7) :
   elle suit l'argent reçu sur les ventes du vendeur — une vente comptant
   compte le jour même, une vente à crédit au fil des règlements, dans la
   période où ils arrivent — moins l'argent rendu sur ses ventes, à la
   date du retour. Une dette éteinte par un retour ne compte pas : rien
   n'avait été encaissé.
5. **L'ITS se saisit à la main** : pas de barème ; le comptable le porte en
   retenue sur la fiche. D33 est corrigé : une cotisation est un taux,
   plafonné ou non — « ou un barème » n'existe pas. À revoir quand un
   comptable le demande, avec une source officielle à jour.

**Les risques nommés** : la commission sur l'encaissé ne paie rien au
vendeur pour un règlement arrivé après son départ (l'écran le dit) ; à la
bascule, une vente à crédit déjà commissionnée sur le vendu (fiche validée
avant D42) ne doit pas l'être une seconde fois à son règlement — la règle
de la fiche est figée dans ses conditions (D41 point 4).

**Mise en œuvre** (28/10/2026, plan accepté avec ses huit choix de
détail) : `avances::donner_avance_sur` (`Saisie` : moyen, motif, date,
mensualité, `du_tiroir`) ; `paie::verser_avec_sur` ;
`caisses::mouvement_especes_sur` écrit la sortie (motifs
`avance_salaire`, `salaire`) ou le retour au tiroir à l'annulation
(`avance_salaire_annulee`, caisse ouverte exigée) ; règles pures
`coeur::avances::{verifier_tiroir, verifier_mensualite, verifier_date}`
(31 jours, la règle des ventes ; prise dans le tiroir = aujourd'hui) ;
colonne `avance.mensualite` ; `retenir_avances` borne chaque avance à sa
mensualité — **par paie** (un journalier payé à la quinzaine rembourse
donc deux fois par mois) ; la commission : `Conditions.commission_sur_encaisse`
(absent = vendu), `paie::encaisse` et `vendu_jusqu_au` (la bascule). Le
journal comptable CA ne lit que `motif = 'depense'` : l'argent du tiroir
n'y est pas compté deux fois. Écrans : Avances (date, case, « retenir par
morceaux »), versement, avertissement sur la dépense « Salaire » de la
caisse, note au départ d'un vendeur, texte ITS dans Cotisations. Tests :
`paie_tiroir_base` 8, `commission_encaisse_base` 5 ; `paie_base` et
`paie_corrections_base` passés sur des ventes payées.

## D43 — L'assistant de création du dossier, au premier démarrage (28/10/2026)

**Le besoin** (le propriétaire) : « comme dans Ciel », un assistant qui
définit la société, les dates de travail du premier exercice et les
réglages qui aident ensuite, au lieu d'une base neuve qui démarre avec
« Ma boutique », l'année civile et `admin123`.

**Retenu** (proposé, accepté le 28/10/2026) :

1. **Connexion d'abord, puis l'assistant prend l'écran.** Le patron entre
   avec `admin` / `admin123` (l'écran de connexion d'une base neuve le
   dit : `/sante` porte `assistant_a_faire`). Pas de route ouverte sans
   mot de passe (Ciel crée son dossier avant toute connexion ; chez nous
   ce serait une porte ouverte au réseau local). L'assistant marche depuis
   n'importe quel poste.
2. **Une marque, pas une devinette** : l'amorçage d'une base neuve pose
   `config_app.assistant_dossier = a_faire` ; une base sans la marque
   (toutes celles d'avant) ne voit jamais l'assistant. Une base de
   démonstration (`GESCOM_DEMO=1`, `donnees_demo`, le banc) la retire
   (`amorcage::mode_essai`).
3. **Le serveur ne sert que l'assistant** tant qu'il reste à faire
   (`assistant::COMMANDES_PERMISES`, refus `ASSISTANT_A_FAIRE`, lu en base
   à chaque appel) : personne ne vend dans un dossier sans nom. Un
   vendeur qui se connecte lit « le patron n'a pas encore créé le
   dossier ».
4. **Les étapes** : vous (nom, identifiant, mot de passe — celui d'usine
   refusé) ; la société (raison sociale obligatoire, adresse, deux
   téléphones, email, NIF, RCCM, site, pied de facture, logo) — elle
   renomme aussi le dossier ; les dates du premier exercice (D21, D38 :
   libres, 5 ans au plus, **elles doivent comprendre aujourd'hui**) ; les
   réglages ; les vendeurs (mot de passe provisoire, à changer) ; le
   récapitulatif et « Créer mon dossier » ; puis la reprise des données
   (articles, fournisseurs), qui vient après : le dossier a alors son
   magasin et sa TVA.
5. **Les réglages** : devise FCFA, montrée, pas réglable (les montants
   sont des francs entiers) ; TVA des nouveaux articles 0 ou 18 % (clé
   `tva_par_defaut:<dossier>`, appliquée par le comptoir, Paramètres et
   l'import) ; premier numéro de facture de l'année, **seulement dans
   l'assistant et si aucune facture n'est sortie** (le préfixe `FAC` ne
   change pas) ; nom du magasin principal ; fond de caisse habituel
   (`fond_caisse_habituel:<dossier>`, proposé à l'ouverture, modifiable).
   Ensuite (le propriétaire, le même soir : « on doit pouvoir changer
   l'état de la TVA dans l'app ») : **l'état de la TVA en tête de
   Paramètres → TVA** (« La boutique facture-t-elle la TVA ? »), et
   Gescom **demande** s'il l'applique aussi aux articles existants —
   oui : tous, en une transaction (`definir_tva_boutique`) ; non : les
   nouveaux seulement. Il remplace l'ancien « Taux TVA global » de cet
   onglet, qui envoyait une commande par article (une coupure laissait
   le catalogue à moitié). Le fond de caisse reste dans Paramètres →
   Société.
6. **Plus de compte `employe` / `employe123` d'usine** : un deuxième mot
   de passe public. Il n'existe plus qu'en démonstration.
7. **Tout en une transaction** (`assistant::terminer_sur`), le serveur
   juge chaque champ (`coeur/assistant.rs`) ; le logo part par sa
   commande. Trace `assistant_dossier_fait` à l'Historique, sans mot de
   passe.

**Ce qu'on ne prend pas de Ciel** : le dossier de démonstration au
choix (le générateur de base de démonstration est un autre chantier) ;
le nombre de décimales (aucune en FCFA) ; régler le préfixe des pièces.

**Les risques nommés** : sur un serveur neuf branché au réseau, une
caisse peut se connecter en `admin123` avant le patron (c'était déjà le
cas ; l'écran le dit) ; un premier numéro de facture ne vaut que pour
l'année en cours — la série repart à 1 chaque 1er janvier, comme
toujours ; `parametres_societe` n'est pas cloisonnée (une société qui
imprime par installation) : l'assistant ne sert qu'au premier dossier,
les suivants se créent dans Paramètres → Dossiers. Gescom Équipe n'a
pas l'assistant : sur une base neuve, ses écrans disent « dossier pas
encore créé ».

**Mise en œuvre.** `noyau/src/assistant.rs`, `coeur/assistant.rs`,
marque posée par `amorcage::amorcer` et `seed` ; verrou dans
`serveur/src/api.rs` ; commandes `lire_assistant`, `terminer_assistant`,
`lire_reglages_dossier`, `definir_reglages_dossier`. Écran
`src/pages/AssistantDossier.tsx` (App le montre à la place de tout),
`ReglagesDuDossier.tsx`, `lib/reglagesDossier.ts`. Tests :
`noyau/tests/assistant_base.rs`, route HTTP
`une_base_neuve_ne_sert_que_l_assistant…`, banc `p1-premier-demarrage`
(`lancer.ps1 monoposte -Neuf -SansDemo`).

## D44 — Les doublons d'articles et de fournisseurs, l'import et l'export (28/10/2026)

**Le besoin** (le propriétaire) : l'import et l'export des fournisseurs,
la gestion des doublons, idem pour les articles.

**Retenu** (proposé, accepté le 28/10/2026) :

1. **Un doublon se reconnaît sans la casse ni les espaces en trop**
   (`coeur::doublons::normaliser_nom` : « Riz 25 kg » = « riz  25 KG ») ;
   les accents comptent. Articles : le nom, et le code-barre. Fournisseurs :
   le même NIF (même entreprise, refus) ou le même nom (homonyme possible).
2. **L'import montre un aperçu avant d'écrire** (`simuler`) : le même code,
   dans une transaction qui retombe — l'aperçu ne peut pas mentir.
   Créés, mis à jour / complétés, laissés (doublons), refusés, ligne par
   ligne.
3. **Articles** : une ligne répétée (même article, même unité) est
   refusée ; un code-barre déjà porté par un autre article refuse SA ligne
   à la création (avant : erreur SQL et tout l'import perdu), n'est pas
   repris à la mise à jour ; un article désactivé du même nom est dit, pas
   mis à jour en silence ; une colonne TVA vide garde le taux d'un article
   existant (avant : remis à 0) et donne celui du dossier (D43) à un
   neuf ; sans « mettre à jour », les unités d'un article créé par le même
   fichier passent quand même. La création dans Paramètres refuse un nom
   vide et un doublon, comme le comptoir.
4. **Fournisseurs** : export CSV (même format que le catalogue, sans le
   « Fournisseur divers ») ; import qui crée, ou **complète** un doublon
   (seulement ses champs vides, jamais son nom), ou le laisse ; à la
   main, un NIF déjà connu est refusé, un homonyme demande « créer quand
   même » (`FOURNISSEUR_HOMONYME`, `forcer`), un nom vide ou le nom
   réservé du « Fournisseur divers » est refusé, à la création comme à
   la modification.

**Ce qu'on ne fait pas** : fusionner deux fiches déjà en double (leurs
pièces, leurs dettes) — un autre chantier ; rapprocher un homonyme par
son téléphone (deux numéros pour une personne, un numéro pour deux
boutiques : trop d'erreurs).

**Mise en œuvre.** `coeur/doublons.rs`, `fournisseurs_csv.rs`,
`catalogue_csv::importer_articles_csv_sur_base` (aperçu, doublons),
`refuser_doublon_article_sur` ; commandes `exporter_fournisseurs_csv`,
`importer_fournisseurs_csv`, paramètre `simuler`. Écran
`ImportCsvAvecApercu.tsx`, `ImportExportFournisseurs.tsx` (page
Fournisseurs, assistant), `lib/homonyme.ts`. Tests :
`noyau/tests/doublons_base.rs`.

## D45 — Le seuil d'alerte des articles (28/10/2026, nuit)

**Le besoin** (le propriétaire) : « on définit le seuil pour les
articles lors de la création ». Relevé : aucun seuil par article ; 5 en
dur au tableau de bord et dans les rapports, 10 dans la page Stock.

**Retenu** (deux choix posés, acceptés) :

1. **Un seuil par article** (`article.seuil_alerte`, unité de base),
   commun aux dossiers comme l'article ; vide : **le seuil du dossier**
   (`config_app seuil_alerte_defaut:<dossier>`, Paramètres → Société,
   **5 d'office** — rien ne change pour les articles existants).
2. **Saisi à la création** (Paramètres → Articles, Achats → nouvel
   article), changé sur la fiche de l'article (`definir_seuil_article`),
   par la colonne **Seuil** de l'import (vide : inchangé), rendu à
   l'export.
3. **Un seul calcul** (`coeur::stock::statut_stock`) : « alerte »
   strictement sous le seuil (le stock minimum de Ciel), « rupture » à 0
   ou moins ; **0 coupe l'alerte**. Tableau de bord (total du dossier ou
   du magasin choisi), rapport du stock et page Stock (la ligne du
   magasin) comptent pareil — fini le 5 ici, 10 là.
4. Le serveur juge : positif ou nul, au plus un million ; un article
   qui ne suit pas son stock n'a pas de seuil (refus qui le dit).

**Pas pris** : un seuil par magasin (proposé, écarté : une saisie par
magasin pour une boutique qui n'en a souvent qu'un).

**Au passage, deux décisions du propriétaire le même soir.** (a) Créer
un **nouveau dossier par le même assistant** et donner **à chaque
dossier sa société** : « on laisse pour cette version » (ALERTES). (b)
L'assistant du premier démarrage a été retiré, puis **rétabli** sur sa
demande (« on peut revenir ici ») : D43 reste telle qu'écrite.

**Mise en œuvre.** Colonne dans `schema.sql`, `persistance/mod.rs`,
`amorcage.rs` ; `coeur::stock::{SEUIL_ALERTE_DEFAUT, verifier_seuil,
statut_stock}` ; `assistant::seuil_defaut_sur` ;
`parametres::definir_seuil_article_sur` ; `creer_article_complet` et
`creer_article_rapide` prennent `seuilAlerte` ; `definir_reglages_dossier`
prend `seuilDefaut`. Écran `ChampSeuil.tsx` (création, fiche),
`ReglagesDuDossier`, badge de `Stock.tsx`. Tests :
`noyau/tests/seuil_base.rs`.

## D46 — La lisibilité : WCAG AA, plus de couleur claire sur fond clair (29/10/2026)

**Le besoin** (le propriétaire) : du « jaune sur jaune » dans
l'Historique de caisse, puis dans le résultat d'un import — « regarder
si le problème est récurrent ». Relevé : **43 encadrés** sur fond
orange, ambre ou jaune pâle dans **22 écrans**, **25 textes** orange
clair (l'orange 500 fait 2,80:1 sur blanc), des boutons orange 600 où le
texte blanc fait 3,56:1. Aucun niveau de lisibilité n'était écrit.

**Retenu** (deux choix posés, acceptés) :

1. **Le niveau : WCAG 2.2 AA** — 4,5:1 pour le texte, 3:1 pour un bord
   ou une icône ; un état se dit aussi en mots.
2. **Un seul style d'encadré d'alerte** : fond de carte (`bg-card`), bord
   gris, la couleur seulement au liseré (`border-l-4 border-l-orange-600`
   ou `amber-600`) et à l'icône (700), texte normal. Un champ surligné
   (date antidatée, remise) : un bord ambre ou orange 600, fond normal.
3. **Les pastilles d'état** gardent leur fond pâle (`bg-*-100`), texte
   **900** (≈ 7:1).
4. **Texte** orange, ambre ou jaune : nuance 700 au moins ; **bouton
   plein** : 700 (texte blanc 5,2:1).
5. **Garde-fou** : `src/lib/lisibilite.test.ts` (`node --test`) relit tous
   les écrans et nomme chaque ligne qui revient en arrière (fond 50 ou
   transparent, texte 300–600, pastille sans 900, bouton 500/600) ; il
   vérifie aussi les contrastes des couleurs retenues. Le thème sombre
   (`dark:`) n'est pas concerné.

**Pas fait** : les couleurs vertes, rouges et bleues ne sont pas
passées au crible (le rouge 600 et le vert 600 frôlent 4,5:1) ; le
parcours au clavier et le zoom 200 % ne sont pas vérifiés. Nommé dans
ALERTES.

**Mise en œuvre.** 105 lignes dans 28 fichiers, par règle (script),
puis les encadrés relus à la main : lignes de tableau (fond neutre, une
bordure de `<tr>` ne s'affiche pas), bords internes des encadrés.

## D47 — Le prêt au personnel sur plusieurs mois (29/10/2026)

**Le besoin** (PLAN-EQUIPE § 5, EQ-1) : 60 000 F prêtés pour la Tabaski
ou la rentrée, retenus 10 000 F par mois sur la fiche de paie ; la
retenue ne dépasse jamais le net, le reste se reporte ; soldé, le prêt se
ferme ; hors caisse comme l'avance (D31, D32) ; journal PA.

**Le relevé** : l'avance étalée de D42 (« X F par paie ») fait déjà
l'essentiel — retenue bornée par la mensualité et par le net, report,
rectificative, trop-versé, double validation, PA 421 / trésorerie et
422 / 421. Un second circuit referait tout cela en double. D47 n'ajoute
que ce qu'un prêt a de plus.

**Retenu** (proposé, accepté tel quel le 29/10/2026) :

1. **Un prêt est une avance d'une autre nature** : la table `avance`
   reçoit `nature` (`avance` | `pret`) et `retenir_des` (le premier mois
   retenu). La ligne de la fiche reste du genre `avance` (sa source est
   le prêt) : validation, rectificative et journal marchent sans
   changer ; le libellé dit « Prêt du … ». `prets.rs` et `coeur/pret.rs`
   portent ce qui est propre au prêt ; l'onglet « Avances » ne montre
   plus les prêts, l'onglet « Prêts » les montre.
2. **Le droit : `paie:valider`** (le patron) pour prêter, rembourser,
   remettre, annuler. 60 000 F sont un engagement de la société, pas un
   dépannage ; aucune permission nouvelle. L'avance reste à
   `personnel:avancer`. Lire les prêts : qui lit la paie (C-1).
3. **Échéancier fixe, compté par mois civil** : mensualité obligatoire,
   plus petite que le montant (sinon c'est une avance) ; première retenue
   sur la paie du mois suivant le prêt, reculable de trois mois au plus.
   Par **mois**, pas par paie : un journalier payé à la quinzaine
   rembourse l'échéance une fois par mois (ce que les fiches validées du
   même mois ont déjà retenu se déduit). Une échéance manquée (net trop
   maigre) **allonge** le prêt, elle ne se double pas : le salaire suivant
   est protégé, la fin prévue recule. Sur une fiche maigre, **les avances
   d'abord**, les prêts ensuite. **Un seul prêt en cours** par personne ;
   le prêt n'entre pas dans le plafond d'avance. Même date que l'avance
   (31 jours en arrière au plus) et même case « pris dans le tiroir ».
4. **Soldé se calcule, ne s'écrit pas** : un prêt est soldé quand il ne
   reste rien (`montant - retenu = 0`). Une rectificative qui réduit le
   net rend ce que l'ancienne fiche avait retenu et retient de nouveau :
   le prêt se rouvre de lui-même.
5. **Un départ** : la fiche qui contient le jour du départ retient **tout
   le reste**, dans la limite du net (solde de tout compte). Ce qui ne
   passe pas reste dû, sur la fiche de la personne et dans « Prêts » ; le
   patron note un **remboursement** (espèces, Orange Money… — PA
   trésorerie / 421, hors caisse) ou une **remise** du reste (PA 658 /
   421, affectation `paie:prets_remis` que le comptable peut changer). Le
   remboursement direct se note aussi pendant l'emploi. Les deux montent
   dans `avance.retenu` (ce qui n'est plus dû) et s'écrivent dans
   `pret_reglement` (daté, pour le journal).
6. **Le reste ne change pas** : annuler seulement si rien n'a été retenu ;
   montants masqués sans droit de paie, à la lecture et dans
   l'Historique ; pas d'impression du prêt dans EQ-1.

**Les risques nommés** : deux fiches de quinzaine du même mois validées au
même instant pourraient retenir chacune l'échéance (la validation
recalcule avant de figer : la fenêtre est étroite, pas nulle). Après
fusion, EQ-2 (état de paie) et EQ-3 (accueil) lisent la table `avance` :
les prêts y entrent s'ils ne filtrent pas `nature`.

## D48 — L'état de paie du mois (29/10/2026) — acceptée le 29/10

**Le besoin** (PLAN-EQUIPE § 5, EQ-2) : savoir d'un coup d'œil ce que le
mois coûte et ce qui reste à payer, personne par personne. Relevé :
aujourd'hui il faut ouvrir les fiches une à une (`FichesPaie.tsx`) ; le
seul total est le coût des salaires de Rapports → CA mensuel
(`paie::salaires_par_mois_sur` : brut + charges patronales des fiches
validées, rangées au mois de la **fin** de leur période). Le CSV existe
pour les journaux (`coeur::journaux::csv` : point-virgule, BOM,
montants entiers) ; l'impression d'Équipe passe par une iframe
(`ApercuBulletin.tsx`) et l'habillage de `lib/impression.ts`.

**Retenu** (accepté tel quel) :

1. **Le mois d'une fiche est celui de la fin de sa période** — la règle
   de `salaires_par_mois_sur`. Une semaine du 28/09 au 04/10 compte en
   octobre, une seule fois. *Pourquoi* : prendre « les fiches qui
   touchent le mois » (comme la liste des fiches) compterait deux fois
   une quinzaine à cheval, et le total ne collerait plus à Rapports.
2. **Une ligne par personne** : la somme de ses fiches **validées** du
   mois (un journalier payé à la semaine en a quatre), avec leurs
   numéros. **Les fiches remplacées ne comptent pas** : leur
   rectificative les remplace, et leurs versements l'ont suivie (D41).
3. **Colonnes** : brut, avances retenues, autres retenues (casse,
   absence, ITS saisi), cotisations salariales, **net**, déjà versé,
   **reste dû** ; et, seulement si le mois en a, les charges patronales
   (hors du net). Le classement se fait sur le **genre** de chaque ligne
   de la fiche, jamais en recalculant : l'état relit ce que la fiche a
   figé. Un genre inconnu (le prêt d'EQ-1, avant fusion) tombe dans
   « autres retenues » : le net reste juste, la colonne « prêt » viendra
   après fusion.
4. **Les totaux** : chaque colonne, plus **le coût du mois** = brut +
   charges patronales — **le même chiffre que Rapports → CA mensuel**,
   et le test le vérifie. Reste dû : la somme des restes positifs ; un
   versé en trop non repris (rare : une avance de trop-versé annulée)
   se dit à part, sur sa ligne et en total, pas soustrait en silence.
5. **Ce qui n'est pas fini se signale, hors des totaux** :
   - les **brouillons** du mois : nom et net provisoire, sous le
     tableau, « à valider — pas comptés » ;
   - les personnes **employées au moins un jour du mois sans aucune
     fiche** (la liste « à préparer » de `paie::lister_sur`) : « pas de
     fiche ». *Pourquoi* : la personne oubliée à la paie est le trou le
     plus probable ; l'état est la liste de contrôle du patron. Mais un
     brouillon n'est pas une dette : il peut encore changer.
6. **Qui le lit : `paie:preparer` ou `paie:valider`, sinon refus**
   (`coeur::lecture`, `RefusSaufUne(PAIE_LIRE)`) — l'état n'est fait
   que de montants, comme le relevé d'une dette (C-1). Un caissier, ou
   qui n'a que `personnel:avancer`, est refusé et ne voit pas l'onglet.
   Dossier courant seulement (C-2).
7. **Lecture seule** : aucune action depuis l'état ; on paie et on
   corrige dans « Fiches du mois ». Le « déjà versé » est celui du jour
   où on lit : l'impression dit « établi le … ».
8. **Imprimer** : A4, par l'habillage du **bulletin** (en-tête, pied,
   filigrane de la société), sans nouveau réglage dans Paramètres →
   Documents ; titre « État de paie — octobre 2026 », tableau, totaux,
   brouillons et « pas de fiche » en bas, « établi le … par … ».
9. **CSV** : fabriqué **par le serveur** (`exporter_etat_paie_csv`),
   même règle de lecture que l'état ; le format des journaux
   (point-virgule pour Excel français, BOM, francs entiers, une ligne
   par personne, une ligne TOTAL) ; nom `etat_paie_2026-10.csv`.
   *Pourquoi* : un seul format, et le refus s'applique au fichier comme
   à l'écran.

**Pas pris** : une ligne par fiche plutôt que par personne (le patron
pense en personnes ; les numéros restent sur la ligne) ; les brouillons
dans les totaux (un chiffre qui bouge encore) ; un état sur une période
libre (le mois suffit ; la semaine se lit dans « Fiches du mois »).

**Risques nommés** : une fiche à cheval sur deux mois apparaît dans le
mois de sa fin seulement (dit en bas de l'état) ; le « déjà versé »
change d'un jour à l'autre (daté à l'impression).

## D52 — Les absences notées, sans calcul légal (29/10/2026)

**Le besoin** (PLAN-EQUIPE § 5, EQ-6) : la grille des jours (F-3) dit
qu'Awa n'est pas venue, pas pourquoi. Le patron veut savoir, à la fin
de l'année, combien de jours de maladie, de permission, de congé et
d'absence chacun a eus — sans que Gescom calcule un droit à congé ni
une paie de maladie (§ 4 l'écarte).

**Retenu** (proposé, accepté par le propriétaire le 29/10) :

1. **Une colonne `presence.motif`**, pas une table à part : le motif
   décrit un jour marqué ; une table séparée pourrait dire « maladie »
   d'un jour effacé ou présent. Dans `schema.sql`, `amorcage.rs` et la
   migration de la fenêtre (`persistance/v2.rs`).
2. **Quatre motifs** : maladie, permission, congé (`conge`), absence. Un
   jour A ou ½ sans motif choisi **est une absence** (enregistré
   `absence` ; une ligne d'avant D52, motif vide, se lit pareil). Pas de
   texte libre : on écrit « maladie », jamais le diagnostic.
3. **Le motif ne change pas la paie.** `paie.rs` et `coeur/paie.rs` ne
   le lisent pas : le journalier est payé de ses jours travaillés comme
   avant ; au prorata, chaque A ou ½ retire quel que soit son motif,
   **congé compris**. Un congé que le patron paie se marque P. La grille
   le dit en une ligne.
4. **Une demi-journée peut avoir un motif** (permission l'après-midi) ;
   elle compte ½ dans le compte de l'année. Un jour P ou effacé n'a pas
   de motif : refusé.
5. **Sur un jour figé par une fiche validée, le motif se corrige encore,
   l'état non** : la paie ne lit pas le motif, et le certificat arrive
   souvent après la paie. Jugé dans la transaction qui écrit.
6. **Commandes** : `marquer_presence` prend un `motif` facultatif
   (`presences::marquer_avec_motif_sur` ; `marquer_sur` reste, sans
   motif) ; `lire_absences_annee(annee)` rend, pour chaque personne qui
   a au moins un A ou ½ dans l'année civile, ses jours par motif. Lecture
   comme la grille (`PERSONNEL_LIRE`). Règle pure : `coeur::presences`
   (`MOTIFS`, `verifier_motif`, `compter_motifs`).
7. **Écran** : un clic sur une case ouvre un petit menu (Présent ;
   Absent ou Demi-journée × les quatre motifs ; Effacer) — deux clics
   pour une absence au lieu de trois. La case affiche A, M, Pe, C, ou ½
   suivi de la lettre ; couleurs inchangées (D46). Sous chaque personne
   de la liste du Personnel : « Absences 2026 : maladie 2 · congé 1 »,
   seulement s'il y en a.

**Pas fait, exprès** : solde de congés, jours acquis, certificat joint,
paie de la maladie, congé payé au prorata (§ 4 ; le point 3 le dit à
l'écran).

**Mise en œuvre.** `noyau/src/presences.rs`, `coeur/presences.rs`,
`coeur/lecture.rs`, `serveur/src/socle.rs`, `src/equipe/JoursTravailles.tsx`,
`src/equipe/Personnel.tsx`. Tests : `noyau/tests/absences_base.rs`.

## D50 — Les clients à relancer (29/10/2026)

**Le besoin** (PLAN-EQUIPE § 5, EQ-4) : dans le Suivi clients de Gescom
Équipe, une liste tirée de la base, sans rien saisir — les clients qui
n'achètent plus, ceux qui doivent depuis longtemps, les meilleurs qui
ralentissent ; un clic note l'échange ou pose le rappel (D34).

**Retenu** (proposé, accepté par le propriétaire le 29/10) :

1. **Qui entre** : les clients nommés et actifs (`statut = 'client'`,
   `actif = 1`, non générique). Une vente annulée n'est pas un achat. La
   vente au comptant passe par « client divers » : **la liste ne connaît
   que les clients qu'on a nommés** — nommé, pas corrigé.
2. **Dormant** : dernier achat il y a **N jours ou plus** ; N = **60
   d'office**, réglage du dossier (`config_app crm_jours_dormant:<dossier>`),
   **15 à 365**, changé avec `parametres:modifier`.
3. **Créance en retard** : une vente non soldée de **plus de 30 jours** —
   la même règle que l'écran Relances de Gescom ; la constante vit dans
   `coeur::crm_relances`. Pas de date d'échéance sur la vente.
4. **Meilleur client qui ralentit** : référence = du 91ᵉ au 360ᵉ jour
   avant aujourd'hui, ramenée à 90 jours (÷ 3) ; « meilleur » = parmi les
   **10 premiers** du dossier par chiffre de référence, avec **au moins
   3 achats** dans la référence ; **ralentit** si son chiffre des **90
   derniers jours** est sous la **moitié** de sa moyenne de référence.
   Des constantes, pas des réglages. Nommé : les retours ne sont pas
   déduits du chiffre ; sur une base de moins d'un an la référence est
   maigre (peu de faux signaux).
5. **Une ligne par client**, ses motifs ensemble. Ordre : créances en
   retard (la plus vieille d'abord), puis ceux qui ralentissent (le plus
   gros chiffre de référence d'abord), puis les dormants (les plus
   récemment endormis d'abord, les plus faciles à faire revenir).
6. **Garde-fou contre le harcèlement** : un client **sort de la liste 14
   jours** après un échange ou une relance de créance, et tant qu'un
   **rappel non fait** l'attend. La liste dit combien sont mis de côté.
7. **Le clic** réutilise les commandes du CRM : « Noter » crée un
   **échange** (genre et texte préremplis, modifiables) ; « Me le
   rappeler » pose un **rappel** pour soi, demain d'office. Même sur une
   ligne de créance, c'est un échange (un seul chemin) — **nommé** :
   l'écran Relances de Gescom ne le compte pas comme relance.
8. **Lecture** : refusée sans `crm:suivre`. Sans `tiers:lire_solde`, le
   motif créance **n'est pas calculé** (paramètre neutralisé, comme le
   filtre « avec dettes » des clients : la présence du client trahirait
   sa dette), et le reste dû est masqué. Sans `rapports:lire`, les
   chiffres d'affaires valent `null` ; le nombre d'achats et la date du
   dernier restent. Le caissier voit dormants et ralentis, sans montant.
9. **Les prospects** restent hors de cette liste : ils ont leur onglet,
   et « dormant » n'a pas de sens pour qui n'a jamais acheté.

**Ajouts** (demandés par le propriétaire, proposés le 29/10, **tous
acceptés le 30/10** — « Oui, tout accepté ») :

10. **L'étape d'un prospect** : `client.etape_prospect` = `nouveau`,
    `contacte`, `interesse` ou `abandonne` ; vide vaut `nouveau`. Pas
    d'autre statut : `statut` reste `prospect` jusqu'à la première vente.
    Un échange noté sur un prospect `nouveau` le passe `contacte`, sans
    rien saisir. Un abandonné qui achète devient client quand même — rien
    ne bloque une vente. Quatre mots, pas un pipeline à étapes (§ 4).
11. **La raison d'un abandon**, obligatoire : trop cher, a acheté
    ailleurs, plus besoin, injoignable, **autre** (une liste fermée
    obligerait à mentir).
12. **Le compte des prospects**, en tuiles en tête de l'onglet Prospects,
    pour un mois choisi (le mois en cours d'office) : créés, **devenus
    clients** (`client.devenu_client_le`, posé par la bascule), les deux
    par origine ; les abandons en cours par raison (un état, pas un
    flux). Les abandonnés sont cachés de la liste d'office (case « voir
    les abandonnés »). Nommé : un prospect devenu client avant ce
    changement n'a pas de `devenu_client_le` et n'est compté nulle part.
13. **Un client « parti »** : `client.parti_le` et `client.raison_sortie`
    (la même colonne que la raison d'un abandon — une fiche est prospect
    ou client, pas les deux). Raisons : prix, concurrent, mécontent, a
    déménagé, autre. Le bouton est sur la fiche 360 et sur la ligne « À
    relancer » ; il s'annule (« Il est revenu ») en cas d'erreur de clic,
    sans compter un reconquis. Le geste est noté au journal.
14. **Il rachète, il redevient actif tout seul**, dans la même aide que
    la bascule prospect (`argent::prospect_devient_client[_sur]`), donc
    dans la transaction de la vente : `parti_le` vidé, `revenu_le` = la
    date. Les **reconquis du mois** se comptent par `revenu_le`.
15. **Garde-fous** : « parti » ne bloque **jamais** une vente, n'efface
    ni l'historique, ni les échanges, ni la créance. **Un client parti qui
    doit de l'argent reste dans « À relancer », pour la créance
    seulement** (l'argent dû ne part pas avec lui) ; il n'est plus ni
    dormant, ni compté parmi les meilleurs clients.
16. **Les partis se voient** en tête de « À relancer » : « Partis : 5
    (prix 2, concurrent 2, a déménagé 1) · reconquis ce mois : 1 », qui
    s'ouvre sur la liste des partis et leur raison. Tout avec
    `crm:suivre` ; ces comptes ne disent aucun montant.

Commandes : `changer_etape_prospect`, `marquer_client_parti`,
`annuler_client_parti` (écritures, `crm:suivre`), `lire_compte_prospects`
(lecture refusée sans `crm:suivre`) ; les partis viennent avec
`lire_clients_a_relancer`.

## D51 — WhatsApp sans service payant : le lien, pas l'envoi (29/10/2026)

**Le besoin** (PLAN-EQUIPE § 5, EQ-5) : envoyer à l'employé le résumé
de son bulletin, et écrire à un client depuis sa fiche 360, par
WhatsApp, sans abonnement ni envoi automatique. Relevé : les téléphones
(`employe.telephone`, `client.telephone`) sont du **texte libre**, jugé
nulle part ; la coque d'Équipe ne sait **ouvrir aucun lien** (une seule
commande, `lire_config_reseau`) ; la caisse ouvre WhatsApp depuis les
relances de créance par `cmd /C start` et préfixe « 223 » à l'aveugle.

**Retenu** (six choix posés, acceptés le 29/10/2026) :

1. **Le lien, pas l'envoi.** Un bouton ouvre `https://wa.me/<numéro>?text=<texte>` :
   WhatsApp (application ou WhatsApp Web) s'ouvre sur la conversation,
   le texte déjà écrit ; **c'est la personne qui appuie sur Envoyer**,
   et elle peut encore le corriger. Ni API WhatsApp Business (payante,
   compte Meta, modèles validés), ni envoi en tâche de fond.
2. **Le numéro** (`src/lib/whatsapp.ts`, pur, testé par `node --test`).
   Espaces, points, tirets, parenthèses ignorés ; on lit :
   - **8 chiffres** (`76 11 22 33`) → malien, `+223` ajouté ;
   - **`+223`, `00223` ou `223`** suivi de 8 chiffres → le même ;
   - **`+` ou `00` suivi d'un autre indicatif** (8 à 15 chiffres en
     tout) → pris tel quel : la diaspora (France, Côte d'Ivoire…) a des
     clients et des employés à Bamako ;
   - **tout le reste est douteux, et le bouton est désactivé avec la
     raison** sous les yeux : pas de numéro sur la fiche ; des lettres ;
     deux numéros dans le champ (« 76… / 66… ») ; une longueur fausse
     (« 7 chiffres : un numéro malien en a 8 ») ; 8 chiffres qui
     commencent par 0 ; un numéro long sans indicatif (« 06 12 34 56 78 »
     — on ne devine pas le pays, écrire `+33…`).
   Pourquoi refuser plutôt que deviner (règle 5) : un lien vers le
   mauvais numéro envoie un salaire ou une créance **à un inconnu**. La
   fiche n'est **pas réécrite** : le numéro lu ne sert qu'au lien ; on
   corrige la fiche si le bouton dit qu'elle est douteuse. Une ligne
   fixe (2…) passe : WhatsApp dira lui-même que le numéro n'y est pas.
3. **Le bulletin** (bouton « WhatsApp » de l'aperçu) : seulement une
   fiche **validée** (numérotée) — un brouillon peut encore changer, une
   fiche remplacée n'est plus la bonne (bouton désactivé, raison dite).
   Le texte : bonjour, la période, le numéro du bulletin, **le net, le
   déjà versé, le reste dû** (« soldée » à zéro ; le versé en trop et
   l'avance reportée s'ils existent), le nom de la société. Pas le
   détail des lignes : il reste sur le papier signé.
   **Le montant jamais sans droit de paie** : l'aperçu lit
   `lire_donnees_bulletin`, que le serveur refuse déjà sans
   `paie:preparer` ou `paie:valider` (`coeur::lecture`) ; le texte est
   fait de ce que le serveur a rendu, et aucun autre écran n'écrit un
   salaire. Rien n'est noté côté employé : le fil d'échanges est celui
   du client (D34), le personnel n'en a pas.
4. **Le client** (fiche 360, à côté du téléphone) : une zone de message
   qui commence par « Bonjour <nom>, », la personne écrit la suite. Pas
   de modèle (créance, promotion) : les relances de créance ont déjà
   leur écran, et la liste à relancer (EQ-4) recevra son bouton après
   fusion.
5. **L'échange se note après confirmation, pas au clic.** WhatsApp
   ouvert, la fiche demande : « Le message est-il parti ? » — **Oui** :
   `creer_echange` (genre `whatsapp`, le texte en « quoi ») ; **Non** :
   rien. Pourquoi : au clic, la fiche 360 garderait des messages jamais
   partis (WhatsApp refermé, numéro absent de WhatsApp) — un fil qui
   ment. Le risque inverse (oublier de répondre Oui) laisse un trou que
   la personne comble à la main, comme avant. Aucune commande serveur
   nouvelle : `creer_echange` exige déjà `crm:suivre`.
6. **Ouvrir le lien.** Dans la coque d'Équipe : `tauri-plugin-opener`
   (déjà dans le `Cargo.lock` et `package.json`, la caisse l'utilise),
   avec une permission **limitée à `https://wa.me/*`** — la fenêtre ne
   peut rien ouvrir d'autre. Pas `cmd /C start` : le texte encodé est
   plein de `%`, que l'invite de commandes peut lire comme des
   variables. Dans un navigateur (essais, Vite) : `window.open`.

**Pas pris** : l'envoi automatique ou groupé, les SMS, les modèles de
message, un bouton WhatsApp pour un employé hors bulletin.

**À noter, pas corrigé ici** : la caisse (`src/pages/Relances.tsx`)
préfixe « 223 » à tout numéro qui ne commence pas par 223 — un
« 00223 76… » y devient « 22300223 76… ». Elle pourra lire le numéro
par `whatsapp.ts` après fusion.

## D56 — L'avance étalée par mois ; la commission d'une vente annulée se reprend (01/11/2026)

**Le besoin** (`ALERTES.md`, ce qui restait de D42) : un journalier payé
à la quinzaine remboursait deux fois par mois une avance « X F par
paie » ; une vente annulée après qu'une fiche validée avait payé sa
commission ne se reprenait pas.

**Décisions du propriétaire** (01/11/2026) : (1) « Une avance étalée se
retient une fois par mois, comme le prêt (D47) : la mensualité est par
mois civil, ce que la première fiche du mois a retenu se déduit de la
seconde ; " par paie " devient " par mois " à l'écran. » (2) « Une vente
annulée après qu'une commission sur cette vente a déjà été versée : la
commission versée en trop devient une retenue sur la fiche suivante de
la personne, dite avec la vente annulée ; rien n'est réécrit sur la
fiche déjà validée. »

**Choix de détail** (écrits avant le code) :

1. **Le mois d'une fiche est celui de son début** (`SUBSTR(du, 1, 7)`,
   comme le prêt). L'avance retient au plus `mensualité − ce que les
   AUTRES fiches validées du même mois en ont déjà retenu`. Une
   rectificative ne compte pas la fiche qu'elle remplace (elle rend ce
   que celle-ci avait retenu, puis retient de nouveau) : même requête
   que `prets_a_retenir`. Le libellé dit ce qui a déjà été retenu ce
   mois-ci. *Pourquoi* : la règle du prêt, déjà éprouvée ; un seul
   modèle pour les deux.
2. **Une avance « tout sur la prochaine paie »** (sans mensualité) et un
   **trop-versé** ne changent pas : tout, sur la première fiche qui a du
   net. La règle ne touche que l'accord « X F par mois ».
3. **Une avance déjà retenue deux fois ce mois-ci au moment de la mise à
   jour** : rien n'est réécrit. Les fiches validées gardent leurs lignes ;
   le mois suivant retient la mensualité normale (pas de rattrapage,
   pas de « crédit » de la retenue en trop, qui a simplement soldé
   l'avance plus vite). Seule une rectificative de la seconde quinzaine,
   si on l'ouvre, recalcule avec la règle du mois et rend l'excédent
   dans son net (c'est ce qu'elle doit faire).
4. **La date de l'annulation** est celle de la pièce d'avoir
   d'annulation (`piece_commerciale`, `avoir_client`, origine
   `annulation`, `piece_origine_id` = la facture de la vente), à défaut
   `vente.modifie_le`. *Pourquoi* : la pièce ne bouge plus ;
   `modifie_le` peut être réécrit par un autre geste.
5. **Une vente annulée compte comme un retour, à sa date** (la règle de
   D42 : « à la date du retour »). Chaque fiche fige dans ses conditions
   le jour jusqu'auquel elle voit les annulations
   (`Conditions.annulations_vues_au`) : la fin de sa période, ou le jour
   du calcul s'il vient avant (valider avant la fin du mois est permis,
   D41 point 5). Une vente annulée **après** ce jour y compte encore —
   même si la fiche est préparée après l'annulation ; une vente annulée
   avant, non. Une rectificative garde le jour de la fiche qu'elle
   remplace. Une fiche d'avant D56 n'a pas ce jour : elle a vu les
   annulations jusqu'au jour de sa validation. *Pourquoi* : une
   rectificative de septembre ne réécrit pas septembre (la décision 2),
   et ce qui a été payé se reprend une fois, ni zéro ni deux. Sur le
   vendu (fiches d'avant D42), même règle.
6. **Ce qui se reprend** : pour chaque fiche **validée** (pas
   remplacée) de la personne qui a vu les annulations jusqu'à un jour
   d'avant celle-ci, la commission de cette vente seule, au taux figé de cette fiche
   (`arrondi(assiette × taux)`, l'assiette de la vente sur la fenêtre de
   la fiche, calculée comme la commission de la fiche) — jamais plus
   que la ligne de commission de cette fiche. « Versée » veut dire
   **portée sur une fiche validée** : la fiche validée est ce qu'on doit
   à la personne, qu'elle ait été payée ou non. Une fiche encore en
   brouillon ne se reprend pas : elle n'a rien versé, elle sera validée
   avec la vente comptée, et la reprise suivra.
7. **Où** : sur toute fiche de la personne (brouillon) dont la période
   finit le jour de l'annulation ou après — « la fiche suivante ». Ce
   qui a déjà été repris (lignes de reprise sur d'autres fiches
   validées, la fiche remplacée mise à part) se déduit : une seconde
   fiche ne la reprend pas, une rectificative la refait à l'identique.
   La fiche n'a pas besoin d'une commission ce mois-là : la reprise suit
   la personne.
8. **La ligne** : un genre nouveau, `reprise_commission`, calculé (pas
   saisi), négatif, `source` = la vente. Libellé : « Commission reprise :
   vente FAC-… du 12/09/2026 annulée le 03/10/2026 (3 % de 50 000 F) ».
   *Pourquoi un genre à lui* : une retenue saisie (`retenue`) se retire
   à la main et va au compte 758 ; la reprise n'est pas un produit, elle
   corrige une charge.
9. **Le journal PA** : la reprise **crédite le compte des salaires**
   (`paie:salaires`, 661) et diminue d'autant la rémunération due (422).
   *Pourquoi* : la commission avait été passée en charge 661 sur la
   fiche validée ; la reprise annule cette charge, elle ne crée pas un
   produit. L'écriture reste équilibrée.
10. **Une reprise plus grande que le net** : retenue dans la limite du
    net (après les cotisations et les retenues saisies), le reste
    **reporté** sur la fiche suivante, comme une avance (D32) ; le
    libellé dit ce qui est reporté. Jamais de net négatif.
11. **L'ordre sur une fiche maigre** : la reprise d'abord (elle corrige
    un gain), puis les avances, puis les prêts (D47).
12. Les cotisations ne se recalculent pas sur la reprise : elles ont été
    calculées et déclarées sur le brut de la fiche validée (rien n'y est
    réécrit). Le comptable corrige à la main s'il le faut.

**Les risques nommés** : une personne partie n'a plus de fiche suivante
— une vente annulée après sa dernière fiche ne se reprend pas (comme un
règlement arrivé après le départ ne rapporte rien, D42). Deux fiches
validées au même instant pourraient prendre chacune la même reprise ou
la même mensualité (la validation recalcule avant de figer : la fenêtre
est étroite, pas nulle — le même risque que D47).

## D53 — Un article rendu sort de la TVA et du chiffre d'affaires, à la date du retour (01/11/2026)

**Tranché par le propriétaire le 01/11/2026** : « Un article rendu sort
de la TVA et du chiffre d'affaires À LA DATE DU RETOUR, au prorata de
la quantité rendue ; une déclaration déjà faite n'est pas réécrite
(règle d'un avoir). »

**Relevé avant d'agir** : le lot B (D39, 27/10) avait déjà rendu nets
des retours le tableau de bord, la courbe, le rapport mensuel, les tops,
la fiche client, et sorti la dette éteinte par un retour de Relances, de
la liste des créances et de l'« Acompte reçu » imprimé. Restaient : la
TVA (rapport TVA, résumé de l'onglet Chantiers), le cahier du jour, le
CA par magasin, le relevé client imprimé et l'onglet Règlements de la
fiche client. Trouvé en lisant : le cahier comptait la dette éteinte
dans « Encaissé aujourd'hui » et « Hors du jour », et `annuler_reglement`
acceptait la ligne `retour` — avec « remboursé », il sortait du tiroir
de l'argent qu'aucun client n'avait versé.

**Choix de détail** (proposés ; les points 4, 6 et 8, qui changent
l'écran et le papier, acceptés par le propriétaire le 01/11/2026) :

1. **TVA rendue = la TVA de la ligne vendue, au prorata de la quantité
   rendue**, cumulée ligne par ligne : après chaque retour, la TVA
   rendue depuis le début vaut `arrondi(montant_tva × qté rendue
   cumulée / qté vendue)`, et ce retour rend la différence. Trois
   retours d'un tiers rendent exactement la TVA de la ligne (100 F, pas
   3 × 33). Règle pure : `coeur::tva::tva_rendue_par_retour`.
2. **Calculée à la lecture, rien de stocké** : pas de colonne nouvelle,
   les retours d'avant comptent aussi. Un retour d'avant v1.3 (sans
   ligne) se rattache à la première ligne du même article dans sa vente.
3. **À la date du retour, au taux de la ligne d'origine** : la période
   de la vente ne bouge pas ; une période qui n'a que des retours à un
   taux a une TVA négative à ce taux (c'est ce qu'on déclare en moins).
4. **La base HT suit** : HT rendu = montant rendu − TVA rendue ; base
   HT et TVA collectée sont nettes. Le rapport TVA garde ses lignes par
   taux et y ajoute `tva_retours`, `ht_retours`, `nb_retours` ; l'écran
   et le papier ont une colonne « TVA des retours », seulement quand la
   période a des retours. **Règle du propriétaire** : sans TVA, on ne
   parle jamais de montant HT, surtout sur le papier — la colonne dit la
   TVA rendue, pas un HT rendu, et aucun HT n'apparaît hors d'un taux.
   **Précision du propriétaire** (01/11) : « la plupart de mes futurs
   clients ne travaillent pas avec la TVA, mais je veux être prêt au cas
   où ». Chez une boutique sans TVA (taux 0, D43), rien de plus à
   l'écran ni sur le papier — ni ligne « TVA 0 F », ni colonne : seul le
   CA net des retours se voit. Les lectures TVA ne prennent que les
   lignes à taux > 0, et la colonne ne s'affiche qu'avec un retour taxé.
5. *(Remplacé par D75 pour les échanges faits depuis le 28/12/2026.)*
   **L'échange ne sort pas de la TVA** (comme du CA, `RETOUR_HORS_CA`) :
   la marchandise de remplacement part sans ligne de vente, la TVA de la
   vente d'origine la couvre. Il compte pourtant dans le cumul de la
   ligne (sa quantité est revenue). Une vente annulée ne compte pas.
6. **Le cahier du jour** : le détail des ventes et son « Total ventes »
   restent la somme des lignes vendues ; le récapitulatif « Chiffre
   d'affaires du jour » devient net (`ca_jour`, `ca_jour_ht`), avec la
   ligne « dont retours du jour ». « Encaissé aujourd'hui » et « Hors du
   jour » ne comptent plus la dette éteinte par un retour ; la colonne
   « Payé » des impayés non plus.
7. **Le CA par magasin** : ventes du magasin moins les retours datés
   dans la période sur les ventes de ce magasin (le magasin de la vente,
   comme le tableau de bord) ; l'encaissé sans la dette éteinte ;
   l'impayé reste ce qui est vraiment dû.
8. **Le relevé client imprimé** : « Réglé » = l'argent reçu ; la dette
   éteinte par un retour a sa colonne « Rendu », qui n'apparaît que si
   une facture du relevé en a. Total − Rendu − Réglé = Reste dû.
9. **Onglet Règlements** : une ligne `retour` n'a ni « Reçu » ni
   « Annuler », mais la mention « Retour ». Le serveur refuse
   `annuler_reglement` et `lire_donnees_recu` sur elle (`coeur::calcul::
   refuser_si_eteint_par_retour`) : l'écran ne protège rien (D27).

## D58 — Les colonnes des pièces commerciales se cochent, sans « auto » (01/11/2026)

**Le besoin** (le propriétaire) : « la plupart de mes futurs clients ne
travaillent pas avec la TVA, mais je veux être prêt au cas où » ; « les
colonnes de mes pièces commerciales doivent être modifiables, affichées
ou pas ; ça affiche la TVA par défaut, je ne veux pas de comportement
automatique ». Avant : l'écran de saisie montrait toujours « TVA % » et
« Remise % » ; le papier choisissait Remise et TVA par `auto`/`oui`/`non`
(défaut `auto`).

**Retenu** (décidé le 01/11/2026 ; points 1, 4, 5 et 7 choisis par le
propriétaire, les autres proposés et écrits ici) :

1. **Trois colonnes se cochent : Référence, Remise, TVA %.** Toujours
   là : Désignation, Quantité (avec son unité, « 3 sacs »), Prix
   unitaire, Total — sans elles une pièce ne se vérifie plus, et l'unité
   fait le prix (sac contre kg). D'office : les quatre fixes seulement.
2. **Plus aucun `auto`.** Une colonne n'apparaît que cochée. Le
   récapitulatif TVA par taux (un bloc, pas une colonne) devient une
   case lui aussi, décochée d'office.
3. **Le réglage vit par genre** dans `ReglageGenre.colonnes` (la liste
   affichée, dans l'ordre du catalogue `coeur::documents::COLONNES`),
   avec le reste des réglages Documents (`config_app`). Seuls les
   genres à lignes en ont : facture, devis, bon de commande, bon de
   livraison (`GENRES_A_COLONNES`). Le reçu, le relevé, le ticket et le
   bulletin gardent leur mise en page. Il vaut **à la saisie et sur le
   papier**. Le serveur refuse une colonne inconnue ou une colonne fixe
   retirée (« refuser plutôt que faire semblant »).
4. **Le menu « Colonnes » de l'écran de saisie** part du réglage du
   genre et **vaut pour cette pièce** : la liste est gardée avec elle
   (`piece_commerciale.colonnes`, JSON), elle se réimprime pareil même
   si le réglage change ensuite. Une case « Garder pour les prochaines »
   change le réglage du genre — **droit `parametres:modifier`**, comme
   Paramètres → Documents ; sans ce droit la case est grisée et dit
   pourquoi. Une pièce sans liste (toutes celles d'avant, le comptoir,
   les conversions, les doublons) suit le réglage de son genre.
5. **Les anciens réglages** : `oui` devient coché ; `auto` et `non`
   deviennent décochés, comme une base neuve ; `reference_article` vrai
   devient la colonne Référence. La conversion se fait à la lecture
   (`coeur::documents::migrer`), un réglage d'avant envoyé par une
   caisse pas encore mise à jour s'enregistre aussi.
6. **La loi d'abord** (le propriétaire, 01/11 : « sans TVA il est hors
   de question que hors taxe soit sur des documents ») : **une pièce
   dont aucune ligne ne porte de TVA n'imprime jamais « HT », « TVA »
   ni « TTC »** — ni la colonne TVA, ni le récapitulatif, même cochés ;
   ses montants sont des prix tout compris, son total est « TOTAL ».
   C'est le seul cas où le papier ne suit pas la case : une case ne
   doit pas faire dire au document une taxe qui n'est pas facturée.
7. **Le garde-fou : cacher une colonne ne change jamais un montant.**
   Le serveur ne lit `colonnes` que pour l'afficher ; il ne remet
   jamais une TVA ou une remise à zéro.
   - **À la saisie** : si une ligne porte une TVA (ou une remise) et que
     sa colonne est cachée, un bandeau le dit avant d'enregistrer
     (« 2 lignes portent une TVA que la colonne cachée ne montre pas ;
     le total en tient compte ») avec un bouton « Montrer la colonne ».
     Les totaux de la saisie montrent la TVA et le total TTC dès qu'une
     ligne en porte (avant : « Net » sans la TVA).
   - **Sur le papier** : dès qu'une ligne porte une TVA, les totaux
     disent Total HT, TVA, TOTAL TTC et la colonne des montants « Montant
     HT », colonne TVA cochée ou non (la loi, pour qui facture la TVA).
     Colonne Remise cachée : « Remise 10 % » en petit sous la
     désignation de la ligne remisée, sinon P.U. × Qté ne tombe pas sur
     le montant.
8. **La règle d'impression est pure et testée** :
   `src/lib/colonnes.ts` (`choixImpression`, `alertesSaisie`), miroir du
   catalogue Rust, sans import d'alias (`node --test`).

**Pas pris** : régler l'ordre des colonnes ; cacher le prix ou la
quantité (le bon de sortie fait déjà la pièce sans montant) ; des
colonnes sur le ticket de caisse (une ligne par article, pas de
tableau) ; le menu dans l'écran « Nouvelle pièce » de la fiche client
(`FicheClient.tsx`, sa propre fenêtre, sans TVA) et dans la
modification d'une pièce (`Pieces.tsx`, quantités seulement).

**Mise en œuvre.** `coeur/documents.rs` (`COLONNES`, `COLONNES_FIXES`,
`GENRES_A_COLONNES`, `valider_colonnes`, `migrer`), `documents.rs`
(`colonnes_de_piece_sur`, `poser_colonnes_piece_sur`) ;
`piece_commerciale.colonnes` (schéma + amorçage) ; `creer_piece` et
`creer_piece_fournisseur` (serveur, version `Base`) prennent
`colonnes`, écrites dans leur transaction ; `lire_donnees_piece` la
rend (deux versions). Écran : `ModalNouvellePiece.tsx` (menu,
bandeau, totaux), `OngletDocuments.tsx` (cases), `genererPDF.ts`.

**Complété le 02/11/2026** (demande du propriétaire : le menu partout
où une pièce se crée ou se modifie, des colonnes qui suivent la pièce).
Ce qui change dans le point 4 et dans « Pas pris » ci-dessus :

- **La fiche client** ouvre la même fenêtre « Nouvelle pièce » que
  Pièces, le client déjà choisi (même menu, même défaut du genre). Sa
  fenêtre à elle est retirée : elle n'avait ni TVA ni menu, et mettait
  la TVA de chaque ligne à 0 — une pièce faite depuis la fiche prend
  désormais la TVA de l'article, comme depuis Pièces.
- **Modifier une pièce** (brouillon, ou émise si elle reste
  modifiable) a le menu, qui part des colonnes **de la pièce** (de son
  genre si elle n'en garde pas). Rien ne part au serveur tant que le
  menu n'est pas touché : la modification ne reprend jamais celles du
  genre (`modifier_piece_colonnes_sur_base`, `colonnes: null` = ne
  bouge pas). Le menu est en haut de la fenêtre et se ferme par un clic
  ailleurs ou Échap : ouvert en bas, il couvrait « Sauvegarder ».
- **Dupliquer, convertir** (devis → commande → BL → facture, commande →
  BL + facture d'un geste, BCF → BRF → FAF) **et l'avoir d'annulation
  d'une facture** recopient les colonnes de la source ; une source sans
  liste donne une pièce sans liste (elle suit son genre). **Recopie
  seulement** : les quatre genres à colonnes ont le même catalogue, une
  colonne de la source a donc toujours un sens chez la cible — rien
  n'est retiré ni ajouté. Dans les deux versions (`recopier_colonnes`,
  `documents::recopier_colonnes_piece_sur`), dans la transaction qui
  crée la pièce.
- Restent sans menu : le comptoir (ticket), les pièces nées d'un retour
  ou d'un achat au comptoir — elles suivent leur genre. **Pourquoi** :
  un ticket n'a pas de tableau (point 3) ; l'avoir d'un retour naît
  d'une vente, souvent un ticket sans pièce ni colonnes à recopier, porte
  sa propre ligne (« Avoir sur retour ») et naît émis, donc figé — il suit
  le réglage du genre facture, que le patron règle dans Paramètres →
  Documents.
- **Le tableau de saisie** prend des largeurs qui font 100 % pour ses
  colonnes visibles (`colonnes::largeursSaisie`, `table-fixed`) : écrites
  pour le tableau complet (104 %), elles laissaient le navigateur
  répartir le reste à sa façon dès qu'une colonne était cachée, et
  en-têtes et champs ne tombaient plus en face (vu par le propriétaire
  sur la capture du banc, 02/11).

## D57 — Le caissier nomme un passant ; « ne pas suivre le stock » se décide dès la création (01/11/2026)

**Les décisions du propriétaire (01/11/2026)** : (1) « Passer en client
ordinaire » demandait `clients:modifier`, que l'employé a et le caissier
non : le permettre au caissier. (2) Un employé pouvait décocher
« Suivre le stock » à la création mais pas le changer ensuite : demander
`parametres:modifier` dès la création, comme ensuite.

**Ce que le code disait vraiment (relevé le 01/11)** : la création
depuis Paramètres → Articles (`creer_article_complet`) exigeait déjà
`parametres:modifier` côté serveur, alors que l'onglet s'affiche avec
`articles:creer` : l'employé voyait le formulaire, cochait ou non, et
TOUTE création était refusée. L'import CSV refusait déjà un article créé
non suivi sans `parametres:modifier` (lot D.11). L'écran créait l'article
puis appelait `changer_suivi_stock` : deux écritures, un article suivi
restait créé si la seconde échouait.

**Retenu** (proposé par l'assistant, choisi par le propriétaire le
01/11/2026) :

1. **Promouvoir demande `clients:creer`**, pas `clients:modifier`, et pas
   de permission nouvelle. Pourquoi : nommer un passant, c'est créer un
   client à partir d'une fiche sans nom — rien d'un client existant ne
   change. Le caissier, l'employé et le patron ont déjà `clients:creer`,
   sur une base neuve (`amorcage::roles`) comme sur une base existante
   (`persistance/v2.rs`) : **aucune migration**, rien de nouveau dans
   Paramètres → Rôles. La permission est une constante du noyau
   (`passage::DROIT_PROMOUVOIR`) que lit la route : le test et la porte
   ne peuvent pas diverger.
   - **Ce que le caissier n'a toujours pas** : `modifier_client` et
     `rattacher_passage` restent `clients:modifier` — rattacher verse
     l'histoire d'un passage sur la fiche d'un client connu, c'est
     toucher un client existant. L'écran le suit : « Passer en client
     ordinaire » avec `clients:creer`, « Rattacher à un client » avec
     `clients:modifier`.
   - **Écarté** : donner tout `clients:modifier` au caissier (il
     renommerait n'importe quel client, changerait téléphone et NIF) ;
     une permission à part (une case de plus, qui ne réglerait rien que
     `clients:creer` ne règle déjà).
   - **Limite assumée** : un rôle fait main qui aurait `clients:modifier`
     sans `clients:creer` perd le geste ; le patron coche « Créer un
     client ». Le geste reste au journal (`passage_promu`, l'Historique).
2. **Créer un article dans Paramètres demande `articles:creer`**, comme
   au comptoir, aux Achats et à l'import — ce que l'onglet promettait.
   `creer_article_complet` reçoit `suivreStock` ; **un article créé non
   suivi demande `parametres:modifier`** (`suivi_stock::DROIT`, la même
   constante que `changer_suivi_stock` et l'import). La règle est jugée
   dans le noyau (`creer_article_complet_sur_base(…, suivre,
   peut_regler_suivi)`), avant toute écriture, et le refus nomme le
   droit. Pourquoi l'élargir plutôt que griser le bouton : l'employé crée
   déjà des articles par trois portes ; lui fermer la quatrième ne
   protège rien, et la seule chose qu'il ne doit pas faire seul — sortir
   un article des écrans de stock (D36) — est gardée partout.
   - **Une seule écriture** : article, unité, ligne de stock et, s'il
     n'est pas suivi, le journal `suivi_stock_change` (comme l'import),
     dans la même transaction. L'écran ne rappelle plus
     `changer_suivi_stock` après la création.
   - **Écran** : sans `parametres:modifier`, la case « Suivre le stock »
     est cochée, grisée, et dit pourquoi (« décocher demande le droit
     Modifier les paramètres »).
   - **Ce qui ne change pas** : les autres gestes de l'onglet (catégories,
     unités, seuil d'un article existant) restent `parametres:modifier`.
     L'employé crée, il ne retouche pas : noté, pas tranché ici.
   - La version `Connection` de `creer_article_complet` n'est plus
     atteignable (les façades refusent toutes, `REFUS_SANS_BASE`, lot
     E) : elle reste telle quelle, au grand nettoyage des façades.
3. **L'import CSV** suivait déjà la règle (lot D.11) ; il lit maintenant
   la même constante. Prouvé avec le reste.
4. **Le test D40 du matin** attend que `/sante` annonce la copie : la date
   n'est posée qu'après `VACUUM INTO` ET la relecture de la copie, donc
   plus de `-journal` à voir. Il compte toujours une seule copie, qui se
   relit, et pas de recopie au redémarrage.

**Preuves** : `noyau/tests/droits_d57_base.rs` (le caissier promeut un
passant, stock, caisse et créance inchangés ; l'employé refusé à la
création sans suivi, sans rien écrire, accepté suivi ; le patron accepté
et le geste au journal ; l'import pareil ; base neuve et base existante ;
le détecteur), et `serveur/tests/routes.rs` par le vrai binaire.

## D54 — L'installation ne perd rien, et reprend la base d'un poste seul (01/11/2026)

**Le besoin** (ALERTES, « Trouvé le 28/10/2026 en écrivant le guide
d'installation ») : la désinstallation de la caisse pouvait effacer la
base d'un poste seul ; installer Gescom Serveur sur un poste qui
travaillait seul le faisait démarrer sur une base neuve et vide, et la
caisse de ce poste paraissait vide. Le propriétaire, le 01/11/2026 :
« La case de désinstallation de la caisse qui efface base, sauvegardes et
poste.json : LA RETIRER — la désinstallation ne touche jamais aux
données ; pour repartir de zéro, on efface le dossier à la main et le
guide dit où. » Et : « Un poste qui travaillait seul installe Gescom
Serveur : L'INSTALLEUR REPREND SA BASE — s'il trouve la base du poste et
que celle du serveur est neuve, il propose de la copier dans le serveur
(l'originale est gardée). Rien n'est perdu. »

**Retenu** (choix de détail, avec leur pourquoi) :

1. **La case disparaît, par le crochet NSIS, sans modèle à nous.** Le
   modèle de Tauri (tauri-cli 2.11.4) crée la case dans
   `un.ConfirmShow` avec le style `__NSD_CheckBox_STYLE` de nsDialogs,
   lit son état en quittant la page, et ne fait `RmDir /r
   $APPDATA\ml.gescom.app` qu'en fin de section si l'état vaut 1. Le
   fichier de crochets est inclus AVANT ces lignes : il redéfinit ce
   style sans `WS_VISIBLE` (la case est créée invisible — c'est le seul
   endroit du modèle qui crée une case nsDialogs), et
   `NSIS_HOOK_PREUNINSTALL`, première ligne de la section, remet l'état
   à 0. Deux verrous : si une version de Tauri change la case, le
   second tient encore, ou la compilation échoue sur une variable
   inconnue — jamais un effacement en silence. Pourquoi pas un modèle
   NSIS à nous (`bundle.windows.nsis.template`) : 900 lignes de Tauri à
   recopier à chaque mise à jour de tauri-cli (`^2` flottant).
   La page de confirmation dit où restent les données. Même crochet
   pour Gescom Équipe (sa case effaçait l'identité du poste, que le
   serveur reconnaît). Gescom Serveur n'avait pas de case et garde déjà
   `C:\ProgramData\Gescom` (vérifié dans `installeur_serveur.nsi`).
2. **La reprise est une commande du serveur, l'installeur ne fait que
   demander.** `gescom-serveur --reprendre <base du poste>`, logique dans
   `noyau/src/reprise.rs`, testée sur des dossiers jetables :
   - **« Neuve »** = aucune vente, aucune pièce, aucun article (un
     dossier créé par l'assistant sans rien d'autre compte comme neuf :
     ce n'est pas une boutique qui a travaillé). Absente = neuve.
   - **La copie** passe par `VACUUM INTO` (cohérente, journal WAL
     compris — une copie du fichier seul perdrait les dernières ventes),
     dans un fichier à côté de la cible ; puis **vérifiée** : intégrité,
     et le même nombre de lignes dans chaque table que l'originale.
     Alors seulement la base neuve du serveur est mise de côté
     (`gescom.db.avant-reprise-<date>`, rien n'est effacé) et la copie
     prend sa place par un renommage. L'originale n'est jamais ouverte
     en écriture.
   - **Les images** (logo, en-tête, pied) sont des fichiers à côté de
     la base dont la base garde le chemin : elles sont copiées dans
     `C:\ProgramData\Gescom` et leurs chemins corrigés **dans la copie**.
   - **Une marque** `reprise.json` est posée à côté de la base du
     poste : le serveur lancé sans `--base` (raccourci de démarrage,
     fenêtre) refuse ensuite de servir cette ancienne base et le dit au
     journal. Sans elle, si le service tombait ou changeait de port, le
     raccourci servirait l'ancienne base sur 40000 et la caisse du poste
     vendrait dedans pendant que les autres vendent dans la vraie.
   - **Refuser plutôt que faire semblant** : base du serveur sur
     PostgreSQL, base du poste abîmée, base du serveur ouverte par le
     service, copie différente de l'originale → rien n'est remplacé,
     un code de sortie et une phrase le disent.
3. **L'installeur du serveur**, dans l'ordre : Gescom (la caisse) doit
   être fermé (Réessayer / Annuler, comme l'installeur de Tauri) ; tout
   `gescom-serveur.exe` encore lancé est arrêté (celui de la fenêtre
   survit à sa fermeture et tenait 40000 : le service ne pouvait pas
   écouter) ; `--reprendre … --examiner` dit s'il y a quelque chose à
   proposer ; sur Oui, la copie ; puis le service démarre. Les textes
   affichés vivent dans le script NSIS (les nombres viennent de la
   commande en ASCII : la sortie capturée par `nsExec` ne garantit pas
   les accents). Installation silencieuse : Oui par défaut — personne
   à qui demander, et l'originale est gardée.
   **Les deux bases ont des ventes** (sans reprise faite avant) : rien
   n'est touché, une boîte le dit, et revient à chaque installation
   tant que ce n'est pas tranché. Trancher pour la base du serveur :
   `gescom-serveur --reprendre <base du poste> --laisser` pose la marque
   sans rien copier (le garde-fou s'applique, la boîte ne revient plus).
4. **`--restaurer` sans `--base`** sur un ordinateur qui a Gescom
   Serveur (`serveur.json` présent) : **refus** qui affiche les deux
   commandes possibles — la base du service (après `sc stop`) et celle
   du compte Windows qui tape. Sur un poste seul, rien ne change (la
   base de l'utilisateur est la seule).

**Le propriétaire a accepté le 01/11/2026** le texte proposé à
l'installation (ci-dessous, chapitre 9 du guide), la boîte quand les
deux bases ont des ventes, le garde-fou de la marque et le refus de
`--restaurer` sans `--base`.
5. **Les messages.** `outils\parefeu.ps1` n'est dans aucun installeur :
   les messages disent « installer (ou réinstaller) Gescom Serveur, il
   ouvre le pare-feu » et, pour un technicien, la ligne `netsh` exacte.
   `--compte-limite` dit « la clé base de serveur.json ».
   `GESCOM_PG_SAUVEGARDE` : le service la lit dans SON environnement
   (`std::env::var`), que Windows lui donne au démarrage de la machine
   — une variable système (`setx /M`), puis redémarrer l'ordinateur ;
   une variable de l'utilisateur ne lui parvient jamais. Le message et
   le guide le disent.

**Pas pris** : copier vers PostgreSQL (un outil à part, à faire avec un
technicien) ; fusionner deux bases qui ont chacune des ventes.

## D55 — Trouver le serveur depuis l'écran de connexion (01/11/2026)

**Le besoin** (ALERTES, 28/10) : l'écran de connexion n'avait aucun lien
vers le réglage du réseau, et Paramètres → Réseau demande d'être
connecté. Une caisse dont le serveur a changé de port ou d'IP restait
coincée sans technicien. Gescom Équipe, sur un poste sans caisse, ne
pouvait recevoir aucune adresse : elle lisait le `poste.json` de la
caisse, sinon `127.0.0.1:40000`. Son écran « Gescom Équipe a besoin du
serveur Gescom » ne s'affichait jamais, et son texte était périmé.

**Décision du propriétaire** (01/11/2026) : « Un lien " Réglage du
serveur " sur l'écran de connexion (caisse et Équipe) : chercher le
serveur sur le réseau, comme la caisse depuis D40, ou taper son
adresse ; gardé pour la suite. »

**Choix tranchés par le propriétaire le 01/11** (les quatre
recommandations) :

1. **Équipe a son adresse à elle**, clé `serveur` de son `equipe.json`
   (le fichier qui garde déjà son empreinte). **Elle l'emporte** sur la
   caisse du poste dès qu'on l'a réglée depuis Équipe. Avant, Équipe
   suit la caisse du poste ; sans caisse, `127.0.0.1:40000`. L'écran de
   réglage dit d'où vient l'adresse et propose « Reprendre celle de la
   caisse », qui efface l'adresse d'Équipe. Pourquoi : l'adresse
   d'Équipe vient d'un geste fait dans Équipe, et un lien qui
   n'aurait aucun effet sur un poste qui a une caisse serait un
   mensonge. Équipe n'écrit jamais dans le `poste.json` de la caisse,
   qui porte aussi son rôle.
2. **L'écran « Gescom Équipe a besoin du serveur Gescom » est retiré.**
   C'est l'écran de connexion, partagé par la caisse et Équipe, qui le
   dit : « Le serveur ne répond pas à <adresse> », avec « Réessayer » et
   le lien. Un seul endroit pour les deux programmes.
3. **Le lien n'apparaît que sur une caisse d'un autre poste, et
   toujours dans Équipe.** Sur le poste qui garde la base, il n'y a
   rien à régler : son serveur est sur la machine et se lance tout
   seul. Changer de rôle reste un geste fait après connexion, avec
   confirmation (D22/D24 révisés, point 7).
4. **Une adresse qui ne répond pas est refusée**, comme au branchement :
   « Enregistrer » ne s'active qu'après un essai réussi, et le message
   dit la raison (injoignable, pas un serveur Gescom, hors de la plage).
   L'ancienne adresse reste. La recherche montre la liste de D40, sans
   changement : nom du poste serveur, adresse conseillée avec son port,
   IP, version.

**Choix de détail** (l'assistant, sans effet sur ce qu'on voit) :

5. **Une seule recherche.** La partie cliente de D40 (`rechercher`,
   `tester_serveur`) quitte `src-tauri/src/reseau.rs` pour le noyau
   (`noyau/src/recherche_serveur.rs`, sans Tauri ni base). La caisse et
   Équipe l'appellent toutes les deux. Pourquoi : Équipe ne peut pas
   emprunter la recherche à la caisse, et une copie ferait le second
   mécanisme que D40 évite.
6. **Équipe dépend donc du noyau**, pour ce module et `protocole`. Elle
   n'ouvre toujours aucune base (D28). La copie de la plage dans
   `equipe/src/main.rs` disparaît. Le coût est une compilation de plus
   longue, mais le noyau est déjà compilé pour la caisse dans le même
   espace de travail.
7. **La règle d'adresse d'Équipe est pure, dans le noyau**
   (`recherche_serveur::adresse_equipe`) et testée : priorité, refus hors
   de la plage, fichier illisible. Une adresse d'Équipe hors de la plage
   (fichier retouché à la main) est ignorée, et on retombe sur la
   caisse. Écrire une adresse hors de la plage est refusé.
8. **Garde-fou : avant connexion, on ne peut toucher qu'à l'adresse.**
   On peut la lire, l'essayer (`/sante`), chercher et l'enregistrer. Pour
   tout le reste, le serveur exige toujours une session. La CSP ne change
   pas : on n'enregistre qu'une adresse de 40000 à 40100.

**Le risque nommé** : n'importe qui au comptoir peut désormais, sans
mot de passe, brancher une caisse sur une autre machine. Les mots de
passe tapés ensuite partiraient chez elle. Ce risque existait déjà au
premier démarrage (écran « Brancher ce poste »). L'écran de connexion
garde l'adresse utilisée bien en vue. Pas d'autre parade pour l'instant :
exiger un mot de passe pour régler l'adresse, ce serait le demander au
serveur qu'on ne trouve plus.

**Pas pris** : un écran de démarrage propre à Équipe ; le lien sur le
poste qui garde la base ; enregistrer une adresse muette « pour plus
tard ».

## D59 — Un réglage illisible arrête, une mise à jour installe par-dessus (24/12/2026)

Le lot 0 de la revue générale du 20/11/2026 (F1, F12, G1, G2, G4, G9) :
ce qui perdait ou cachait des données chez un client installé.

**Tranché par le propriétaire** :

1. **`mettre-a-jour-poste.ps1` installe par-dessus**, il ne désinstalle
   plus. Révise sa demande du 01/11 (désinstaller puis installer).
   Pourquoi : un installeur refusé par Windows après la désinstallation
   laissait la boutique sans Gescom.
2. **L'installeur du serveur n'écrit plus `serveur.json` lui-même**, et
   s'arrête avant de rien changer si celui en place ne se lit pas.

**Décidé en codant** :

3. **Absent, lu, illisible : trois cas** (`noyau::fichier_reglage`). Seul
   « absent » autorise les défauts. Pourquoi : le même repli muet
   existait à cinq endroits ; en corriger un déplaçait la base vide.
4. **Un `serveur.json` illisible arrête aussi le serveur lancé sans
   `--base`** (raccourci, fenêtre) : sinon il servirait la base du poste
   sur 40000 à la place de celle du service.
5. **Le service s'arrête proprement** sur un contenu illisible (Windows ne
   le relance pas en boucle) ; il se laisse relancer si le fichier est
   seulement tenu par un autre programme.
6. **`poste.json` abîmé : l'écran le dit**, avec « Réessayer » et « Régler
   ce poste à nouveau ». L'ancien fichier est gardé, renommé
   `poste-illisible-<date>.json`. Pourquoi pas un simple refus : une
   boutique seule doit pouvoir repartir sans technicien.
7. **Tables, colonnes, puis index** (`persistance::schema_en_deux`), sur
   les deux moteurs.
8. **Le refus nomme la base qui servait jusqu'ici.** Un client dont le
   réglage était déjà illisible a ses ventes dans la base par défaut,
   `gescom.db` à côté de `serveur.json` ; corriger seulement le chemin
   ouvrirait une base vide. Le serveur, l'installeur, le script et le
   guide le disent.

**Le risque nommé** : sur une caisse, « Régler ce poste à nouveau » puis
« Ce poste garde la base » en ferait un poste principal sur une base vide,
comme au premier démarrage. L'écran ne rappelle pas encore l'ancien rôle,
que le navigateur connaît (`pont.ts`) : au propriétaire de dire s'il le
veut.

**Pas pris** : le même refus pour `equipe.json` (il ne porte que des
choses qu'on redemande à l'écran).

## D60 — L'import d'articles refuse au lieu de deviner (24/12/2026)

Le lot 1 de la revue générale (F2, F3, F4), demandé par le propriétaire.
La revue disait quoi refuser ; les choix de détail :

1. **Une colonne absente ou une cellule vide ne s'écrit pas** : facteur,
   TVA et unité d'un article existant restent. Pourquoi : un fichier
   `Nom;Unite;Prix` faisait passer le sac de 50 kg à 1 kg, et la vente
   d'un sac ne sortait plus qu'un kilo.
2. **Sans unité écrite, la ligne vise l'unité de base.** Avant, elle en
   créait une seconde, « unité ».
3. **Une unité nouvelle sur un article existant exige son facteur.**
4. **« 600,00 » se lit 600**, alors que la revue proposait de refuser toute
   virgule : des centimes nuls n'ont qu'une lecture, et un tableur les
   écrit souvent. « 12,500 », « 12,5 », « -500 » se refusent.
5. **« TVA % » : à partir de 1, un pourcentage.** « 1 » valait 100 %.
   Au-delà de 100, refus.
6. **Le stock ne se juge qu'à la création** : un export peut en porter un
   négatif, et celui d'un article existant n'est pas lu.
7. **Un export sans ses titres refuse le fichier entier** (plus de huit
   colonnes remplies).

**Pas pris** : F5, un fichier enregistré par Excel en Windows-1252
(« Caf� moulu ») ; il se lit à l'écran, avant le serveur.

## D61 — Un statut ne change que par les chemins permis (24/12/2026)

Le lot 2 de la revue générale (A3, A4, A8, B1, B3, B9, C4, D8, I3),
demandé par le propriétaire. Le statut d'arrivée s'écrivait sans regarder
celui de départ. Les règles sont pures (`coeur::etats` pour le chèque, la
caisse et la vente, `coeur::pieces` pour les pièces) et appelées par les
deux versions de chaque commande. Décidé en codant :

1. **Le chèque** : reçu → déposé → encaissé ou rejeté ; un dépôt se défait.
   Rejeté est une fin : si le client repaie, c'est un nouveau règlement.
2. **Un chèque rejeté dont le règlement était déjà annulé** ne compte rien
   de plus. Pas dans la revue : trouvé en écrivant les tests.
3. **Une vente annulée ou irrécouvrable le reste** quand un paiement se
   défait. Le chèque rejeté est noté, la vente ne revient pas en créance.
4. **Une caisse se ferme une fois**, et ne s'ouvre pas sur un fond négatif.
5. **Une pièce qui a fait bouger le stock elle-même ne s'annule pas
   seule** : une facture fournisseur passe par « Annuler par un avoir
   fournisseur », un avoir fournisseur ne s'annule pas (saisir un achat si
   la marchandise revient). Les bons, eux, ramènent leur marchandise.
6. **Annuler une facture rouvre son bon** (« émis ») quand il n'a plus
   d'autre descendant ; de même pour la commande d'un bon annulé. Pas
   après une annulation PAR AVOIR : la marchandise est revenue avec lui.
7. **À la main, une pièce ne va qu'entre brouillon, émis et accepté.**
   Annulé, payé, validé, transféré sont la conséquence d'un geste.
8. **Seule la facture d'une vente non réglée se fige** (« validée »).

**Reste nommé** : `changer_statut_piece` passe encore une facture de
brouillon à « émis » sans la valider, donc sans vente ni stock. L'écran ne
le propose pas ; un test existant s'en sert (`pieces_base`).

## D62 — Le serveur juge la saisie dans toutes les écritures (25/12/2026)

Le lot 3 de la revue générale (A2, A10, B7, B10, C1, C2, D12, I1),
demandé par le propriétaire. D27 n'était appliqué qu'à deux commandes.
Décidé en codant :

1. **Le facteur et le prix de référence se relisent en base**
   (`noyau::unites`), à la vente, à l'achat et au retour fournisseur. Ce
   que le poste envoie ne compte plus. **Le prix de référence se compare
   TTC** : la base le garde hors taxe, le comptoir vend TTC (D8) ; sans
   cette conversion, une remise de 18 % serait passée inaperçue.
2. **Les plafonds se jugent dans le noyau, plus dans la poignée du
   serveur** : la remise sur le prix relu, le crédit sur ce qui reste
   VRAIMENT dû une fois le règlement écrit. Deux contournements fermés,
   que la revue n'avait pas : annoncer un avoir qui n'existe pas, dire
   « comptant » une vente jamais payée. Valider une facture à crédit est
   jugé pareil.
3. **Un acompte tient dans son total**, côté client comme fournisseur :
   refusé au-delà, pas ramené en silence.
4. **Le total d'une facture fournisseur est HT + TVA**, celui que lisent la
   dette et les écrans : payée comptant, elle restait due de sa TVA.
5. **Un règlement fournisseur vise une facture ouverte de ce
   fournisseur**, par un moyen connu ; de même pour la dépense, le retour
   et ses moyens.
6. **La garde d'exercice est exhaustive** : chaque commande qui écrit est
   dans `dossiers::date_d_ecriture` ou dans `ECRITURES_SANS_DATE`, et un
   test du serveur échoue si elle n'est dans aucune. Émettre un bon,
   importer des articles et reprendre un suivi de stock y échappaient.

**Reste nommé, au propriétaire** :
- le taux de TVA d'une LIGNE de vente n'est pas borné : un test existant
  (`journaux_comptables_base`) vend avec « 18 » au lieu de 0,18 ;
- le prix unitaire d'une pièce (devis, facture) se tape librement : le
  baisser échappe au plafond de remise, qui n'y juge que le pourcentage.

## D63 — Une annulation rend ce qui a été versé, pas plus (25/12/2026)

Le lot 4 de la revue générale (A1, A5, A7, B4, B5, B11). Règles pures
dans `coeur::annulations`, appelées par les deux versions. Décidé en
codant ; les points 2 et 4 touchent l'argent : **validés par le
propriétaire le 26/12/2026** (« Oui, garder les quatre »).

1. **Un avoir se consomme sur la vente qu'il paie** : celle de ce client,
   ni annulée ni irrécouvrable, et jamais plus que ce qu'elle doit. Le
   surplus reste au client.
2. **Un échange éteint d'abord la dette** (D33 appliqué à l'échange ; D75 :
   la dette de l'article pris est désormais sur sa propre vente). Le
   client qui n'a rien payé ne reçoit ni argent ni avoir : il ne doit plus
   que l'article pris. La fenêtre le dit avant et après.
3. **Annuler un règlement par avoir rend l'avoir.** Refusé si un retour a
   déjà rendu ce règlement ; de même quand l'annulation sort des espèces.
4. **Annuler un achat** ne ressort que la marchandise pas encore rendue,
   en une seule transaction :
   - rien n'a été payé : la dette s'efface, aucun crédit ; « le
     fournisseur rembourse » est refusé, il n'a rien à rendre ;
   - tout a été payé : l'avoir (ou l'argent) vaut ce qui a été payé ;
   - payé ou rendu en partie : le remboursement vaut l'acompte ; en avoir,
     **la facture reste dans la liste, soldée par son avoir**, comme après
     un retour ordinaire. C'est la seule écriture juste sans nouvelle
     colonne.
5. **Ce qui a été payé sur une facture annulée ne se compte plus à côté de
   son avoir** : la liste et la fiche fournisseur retranchaient les deux et
   contredisaient le relevé. Les anciennes annulations s'affichent donc
   autrement, sans qu'une ligne soit réécrite.
6. **Annuler une facture client** rend la valeur de ce qui revient, moins
   la dette, dans la limite du versé ; l'avoir revient en avoir (D15).

**Reste nommé** : un ancien achat impayé annulé par avoir avant ce lot
garde son crédit inventé (à corriger à la main) ; un retour fournisseur
ordinaire ne rend pas la TVA ; `annuler_facture_par_avoir` (sans écran)
ne juge pas le plafond de remboursement ; A6 et A11 ne sont dans aucun lot
de la revue.

## D64 — La table des lectures ferme par défaut (25/12/2026)

Le lot 5 de la revue générale (C5, C9, D6 et l'inventaire).

**Tranché par le propriétaire le 25/12/2026** (exemple : Fanta, caissière,
sans le droit de voir les soldes) :

1. **La caisse ouverte par un autre** : elle voit le fond, les entrées et
   les sorties du tiroir où elle travaille. Un salaire ou une avance s'y
   voit comme une sortie, **sans le nom ni le montant**.
2. **La liste de tous les avoirs ouverts** est réservée à qui voit les
   soldes ou gère les avoirs. L'avoir du client servi se lit toujours.
3. **La fiche d'un client** montre ses factures sans payé ni reste, et
   « Impayés seulement » ne filtre plus. Le reste d'UNE facture se lit en
   l'ouvrant ou sur le reçu.

**Décidé en codant** :

4. **Une lecture est classée, ou le test échoue** : une règle dans
   `coeur::lecture::regles`, ou sa raison dans `LECTURES_OUVERTES`
   (`chaque_lecture_est_classee`, côté serveur).
5. Le résumé de TVA suit le rapport de TVA (`rapports:lire`).
6. **Le cahier du jour** cache le prix d'achat (achats, retours, qui sont
   tous chiffrés au coût) et le reste de chaque client à qui n'a pas ces
   droits ; de même la créance dans le palmarès des clients, et le payé
   d'une pièce fournisseur.
7. **Une valeur cachée s'affiche « — » ou « masqué »**, jamais 0.

**Écarté** : `lire_fournisseur_detail` (C5) ne rend que l'identité du
fournisseur, la revue se trompait.

**Limites, à connaître** :
- le total des sorties de la caisse reste juste : qui connaît toutes les
  autres sorties retrouve le montant d'un salaire par soustraction ;
- la liste de l'écran Pièces garde le reste de chaque facture, dont
  dépend le bouton « Encaisser » : filtrée sur un client, elle dit encore
  sa dette ;
- les journaux comptables montrent les achats à leur prix : une écriture
  équilibrée ne se masque pas ;
- la fiche client montre le chiffre d'affaires du client.

## D65 — Un texte saisi ne devient jamais du code (25/12/2026)

Le lot 6 de la revue générale (G3, G5, H3).

1. **Une seule fonction, `esc` de `lib/impression.ts`.** Les trois copies
   (reçu, relevé, manuel) sont parties. Tout ce qui vient d'une saisie ou
   du serveur y passe : noms, notes, mais aussi images et devise, que la
   facture A4 laissait passer.
2. **Un papier se fabrique dans `src/lib/generer*.ts`**, plus dans un
   écran : cahier du jour, rapports, stock, transfert et étiquettes y sont
   passés, tels quels.
3. **`npm run verifier:papiers`** piège tous les textes de chaque papier et
   échoue si l'un d'eux devient du code, si un générateur n'a pas son
   exemple, ou si un écran refait un papier chez lui.
4. **La mention de bas de page garde le gras et les retours à la ligne**
   (`<b>`, `<br>`, un `style` simple). Le reste s'imprime en clair : un
   lien ou un script écrit là ne marche plus.
5. **La console du serveur n'écrit que du texte** (`textContent`), et sa
   page n'exécute que son propre script (politique de sécurité avec un
   jeton tiré à chaque chargement).

**G5 n'était pas exploitable** : la fenêtre d'impression est ouverte sur un
fichier, et la version livrée de Tauri (2.11.5) refuse toute commande à une
page qui n'est pas celle de l'application. À revérifier si l'on déclare un
jour une permission `remote`.

## D66 — L'écran dit ce qu'il sait (25/12/2026)

Le lot 7 de la revue générale (E1, E2, E5, E8, E9, E10, H5, H6, H7, H9).
Le contrat de la clé et le total d'une pièce sont ceux du lot 8 (D67) :
les deux lots se livrent ensemble.

1. **Une vente part une seule fois.** Elle porte une clé (`cle`), tirée
   quand le panier commence. Refus et réponse perdue sont deux issues :
   après un refus rien n'est écrit, le panier reste ; sans réponse, l'écran
   se fige sur « peut-être déjà enregistrée » et renvoie **le même envoi**.
   Il survit à un changement de page, pas à la fermeture de Gescom.
2. **L'écriture est seule dans son `try`.** Le chèque, la facture et la
   relecture ont chacun leur avis, qui commence par « Vente enregistrée ».
   Fait aussi dans Achats, Retour fournisseur, Retour sans facture et la
   création rapide d'article (ajout au brief, accepté par le parent).
3. **Une lecture qui échoue prend la place des chiffres**
   (`EchecLecture`), avec « Réessayer ». Seule la dernière demande écrit
   l'écran. Un papier imprime la période des chiffres affichés.
4. **Un montant se tape dans `MoneyInput`**, gardé par
   `src/lib/argent-ecran.test.ts`. Les plafonds gardent un champ ordinaire
   (le parcours `c3` relit « 50000 »), lu par `lirePlafond`.
   `ModalNouvellePiece`, `FiltresAvances` et `Pieces` sont corrigés aussi
   (ajout au brief, accepté par le parent). Un montant de filtre illisible
   se dit sous les filtres, et la liste n'est pas filtrée dessus.
5. **Une saisie illisible se redemande.** Quantité vide : refusée. Prix
   effacé : refusé, avec « ou 0 pour un cadeau ». Prix « 0 » tapé : 0 F,
   la règle déjà écrite dans `coeur/saisie.rs` (« prix nul = cadeau »).
6. **Une remise en francs déplace un prix de quelques francs pour tomber
   juste** quand c'est possible ; sinon l'écart s'affiche (**validé par le
   propriétaire le 26/12/2026**). En pourcentage on
   ne déplace aucun prix : un franc ferait dépasser le plafond.
7. **Chaque encaissement repart des espèces.** Un chèque demande son
   numéro : le serveur le refusait déjà sans.

8. **Le panier suit le taux de TVA de ses articles** (demande du porteur,
   avec `correctif/tva-boutique`). À chaque relecture des articles, et
   après une vente refusée, les lignes prennent le taux frais ; le prix
   tapé reste, le total est recalculé (`lib/tvaPanier.ts`).

9. **Le total de la saisie d'une pièce est net + TVA** (`totauxSaisie`),
   la règle de `coeur::pieces::totaux` du lot 8. **À fusionner avec le
   lot 8** : seul, l'écran dirait 29 100 et l'ancien serveur 30 000.

**Vu en chemin, pas corrigé** :
- Même faute que E1, sans argent : `equipe/SuiviClients.tsx`,
  `equipe/ClientsARelancer.tsx`, `EditeurDossiersUtilisateur.tsx`.
- Même faute que E9, encore muette (console seulement) : Pieces, Stock,
  Fournisseurs, Retours, Transferts, Relances, FicheClient,
  FicheFournisseur, Parametres, OngletChantiers, OngletHistoriqueCaisse.
- `ModalNouvellePiece` : quantité effacée revient à 1 (visible dans le
  champ) ; le premier clic sur « Créer » un article ne fait rien quand le
  nom vient de la recherche.
- `Pieces`, côté fournisseur : le filtre de montant s'affiche mais le
  serveur n'a pas ce paramètre, il ne filtre rien.
- Un article ajouté par le scanner arrive sans taux (E6) : la relecture des
  articles lui remet désormais le sien.
- `Rapports`, onglet TVA : la période envoyée n'est pas affichée.
- Comptoir : une remise de 10 % sur un prix comme 996 F donne 10,04 % une
  fois arrondie ; avec un plafond de 10 %, le serveur la refuse.
- Le chèque du même numéro et de la même banque est refusé tous dossiers
  confondus (`cheques.rs`).

## D67 — Un même chiffre a une seule définition (25/12/2026)

Le lot 8 de la revue générale (A9, D2, D3, H1, I2, I4, I7 ; A6, A11, A12 ;
la moitié serveur de E1).

**Tranché par le propriétaire le 25/12/2026** :

1. **La tuile Caisse montre deux montants nommés** (« les deux
   spécifiés ») : les billets dans le tiroir, et ce qui est hors tiroir
   (Orange Money, Moov, chèques). Le premier est celui de l'écran Caisse.
2. **Un article en stock négatif vaut 0 F, et se signale**, partout :
   magasins, rapport, état du stock.

**Le point 4, la ligne écrite en deux pour tomber juste, validé par le
propriétaire le 25/12/2026** (« Oui, garder »).

**Décidé en codant.** Le point 7, la feuille de comptage sans les articles
non suivis, **validé par le propriétaire le 26/12/2026** (« Oui, garder »).
Le point 5 est sans objet pour l'instant : l'application n'est pas en
production (dit le même jour). Le point 9 est technique.

3. **Le total d'une pièce** (`coeur::pieces::totaux`) : HT − remise = net,
   net + TVA = TTC. La remise globale baisse aussi la TVA et s'arrondit
   ligne par ligne. Le papier, la liste, la validation et le récapitulatif
   de TVA lisent cette fonction.
4. **Le client doit ce que dit le papier** (A9), sans colonne nouvelle.
   Toutes les lectures font SUM(prix × quantité) avec un prix entier :
   2 000 vis pour 29 100 F s'écrivent 1 100 à 15 F et 900 à 14 F
   (`calcul::parts_au_franc`). Une seule ligne quand le prix tombe juste.
   Un seul mouvement de stock.
   - *Écarté* : une colonne « montant » sur `ligne_vente`. Plus lisible,
     mais une migration et une soixantaine de lectures à changer.
   - *Effet visible* : la fenêtre de retour et le cahier du jour montrent
     alors deux lignes du même article. Rendre UNE vis rend 15 F ou 14 F
     selon la ligne choisie ; tout rendre rend 29 100 F.
   - Au poids, un produit qui ne tombe pas sur un franc entier relève la
     quantité d'un millionième de franc : SQLite tronque les sommes. 300
     factures tirées au sort tombent juste sur les deux moteurs.
5. **Une facture validée avant ce lot n'est pas réécrite** : son papier
   et sa créance disent ce qu'ils disaient. Sans TVA, le papier A4 d'une
   telle facture reste donc contradictoire (TOTAL 29 100, RESTE DÛ
   30 000), et le ticket dit 30 000.
6. **Une créance** (`calcul::creance`, `creances::ouvertes`) : une vente
   ouverte ou payée en partie, et ce qu'elle doit encore, vente par vente.
   Ni annulée, ni irrécouvrable, ni résidu de 5 F. Onze écrans la lisent :
   comptoir, liste et fiche des clients, état des créances, tableau de
   bord, rapport par ancienneté, palmarès, chiffre du mois, comparatif des
   magasins, cahier du jour, relances.
7. **La valeur du stock** compte les articles suivis (D36) des magasins
   ouverts. Un magasin fermé garde sa valeur sur sa propre ligne. L'état
   du stock imprimé (la feuille de comptage) ne liste donc plus les
   articles non suivis, ni le rapport un magasin fermé.
8. **Les quantités des palmarès sont dans l'unité de base** : un sac de
   50 kg compte 50, au prix d'achat du kilo.
9. **La clé d'une vente** (E1) : un uuid tiré par l'écran devient son
   identifiant. Un second appel rend la première réponse, avec
   `deja_enregistree`, avant tout refus. Ce qui n'est pas un uuid est
   refusé (l'autre choix : l'ignorer, et la vente se dédoublerait sans
   le dire).
10. **Une vente du comptoir, une facture** (A12) : une transaction, la
    vente prise d'abord. Rappelée, la commande rend la facture existante.
11. **Un paiement appartient à la session où il a été SAISI** (`cree_le`),
    pas à la date de l'affaire (A6), côté client et côté fournisseur. Une
    avance imputée plus tard sur une facture garde son heure de saisie.
12. **Le plafond de remboursement juge l'argent qui sort** (A11) : ni un
    avoir gardé, ni la valeur d'un échange — seulement son reliquat.

**Reste nommé** :
- l'état du stock double un article qui a deux unités de facteur 1 (I6) ;
- `CAST(SUM(…))` tronque sur SQLite et arrondit sur PostgreSQL (F11) ;
- une facture FOURNISSEUR avec remise globale : sa dette additionne HT +
  TVA sans la remise (D62, point 4), son papier la déduit ;
- un versement global au fournisseur ANNULÉ se réimpute quand même sur la
  facture suivante, son annulation non : la facture paraît payée
  (`argent::reallouer_globaux_sur`). Trouvé en écrivant les tests ;
- l'exercice de la date et les permissions se jugent dans le serveur, avant
  la clé (`api.rs:513`) : une vente renvoyée après la clôture de son
  exercice est refusée alors qu'elle existe ;
- `outils/papiers-exemples.ts` n'a pas d'exemple avec `par_taux` ni
  `en_negatif` : `verifier:papiers` ne passe pas par ces deux bouts ;
- le tableau de bord compte des VENTES impayées et écrit « clients » ;
- `creer_facture_depuis_vente` pour une vente inconnue crée une facture
  vide (déjà ainsi avant).

## D68 — « Non, pas de TVA » la coupe vraiment (25/12/2026)

**Signalé puis tranché par le propriétaire le 25/12/2026** : « meme si
desactive c'est repris sur les vente pos » ; à la question « Non doit-il
couper la TVA sur toutes les nouvelles ventes ? » : « Oui, partout ».
Change D43 (point 5), où la réponse ne fixait que le taux des nouveaux
articles : le comptoir suivait toujours l'article.

1. **« Non »** : aucune TVA sur une nouvelle vente ni une nouvelle pièce
   client, quel que soit le taux de l'article. Règle pure :
   `coeur::tva::taux_applique`, appliquée à la lecture du catalogue
   (`lire_articles_avec_unites`) et au prix de référence (`unites`), sinon
   la coupure passerait pour une remise de 15 %.
2. **« Oui », ou pas encore de réponse** : chaque article suit son taux.
   Une boutique qui n'a jamais répondu ne perd donc pas sa TVA.
3. **Le serveur refuse une ligne taxée** quand la réponse est « Non »
   (panier ouvert avant, taux tapé à la main). L'avoir client fait
   exception, il rend la TVA d'une vente d'avant ; un document déjà fait
   se valide et se convertit avec la sienne. Les achats ne sont pas
   concernés : c'est la TVA du fournisseur.
4. **La réponse est celle du dossier** ; le taux des articles n'est pas
   réécrit, il revient si la boutique repasse à « Oui ».
5. **Paramètres → Société ne répond plus « Non »** en enregistrant le fond
   de caisse, et recliquer sur « Non » permet de remettre les articles à 0.

**À vérifier à la mise à jour** : une boutique qui taxe par article et
dont la réponse est « Non » (l'écran Société l'écrivait en silence)
cessera de facturer la TVA. Répondre « Oui, 18 % » avant de vendre.

## D69 — Une commande n'a qu'une version (25/12/2026)

Le lot 9, dernier de la revue générale. Demande du propriétaire :
« continue avec le lot 9 ».

La fenêtre n'ouvre plus aucune base depuis le 27/10 : tout passe par le
serveur. Il restait 262 fonctions sur `rusqlite::Connection` et leurs
façades Tauri, que rien n'appelait plus, sauf des tests. Chaque
correction des lots 2 à 8 a donc été écrite et vérifiée deux fois.

1. **Le noyau n'a plus qu'une version de chaque commande**, sur `Base`,
   pour SQLite et PostgreSQL. L'explication écrite sur l'ancienne est
   passée à celle qui reste. Le suffixe `_sur_base` / `_sur` demeure :
   renommer aurait touché tout le serveur sans rien changer.
2. **La fenêtre n'a plus que ses huit commandes** (imprimer, ouvrir un
   fichier, le rôle du poste) : `impression.rs`, `reseau.rs`, `garde.rs`.
3. **Ce qui garde une `Connection`** est propre au fichier SQLite :
   l'ouvrir et mettre à jour une base ancienne (`persistance`), l'amorcer
   (`seed`), la copier (`sauvegarde`), reprendre celle d'un poste
   (`reprise`), et le démarrage du serveur (`postes`, `sessions`).
4. **Un contrôle ne vivait que dans l'ancien code** : « compteurs de
   numérotation en retard sur les pièces émises » (un numéro déjà pris
   ressortirait, et la vente serait refusée devant le client). Il est
   dans `parametres::anomalies_metier_sur_base`, donc le diagnostic de
   Paramètres le dit de nouveau, sur les deux moteurs (**validé par le
   propriétaire le 26/12/2026**).
5. **Les tests** : un test qui juge une règle est réécrit sur `Base` ;
   seul celui dont la règle est déjà jugée ailleurs est retiré. La liste
   est dans le JOURNAL.

**Trouvé, pas corrigé** :
- `idx_caisse_ouverte_par_utilisateur` (pas deux caisses ouvertes au même
  nom) n'est posé que par `persistance/v2.rs` : une base PostgreSQL ne l'a
  pas. Sans effet aujourd'hui, l'ouverture refuse déjà une seconde caisse
  dans le dossier. L'ajouter touche au schéma : au propriétaire.
- `src-tauri/Cargo.toml` garde quatre bibliothèques dont la fenêtre ne se
  sert plus (`rusqlite`, `bcrypt`, `base64`, `dirs`).
- `outils/generer_socle.py`, qui fabriquait le serveur à partir des
  façades, est parti avec elles.

## D70 — Un achat rendu en entier ne se paie plus (26/12/2026)

Trouvé en essayant la vraie fenêtre ; corrigé à la demande du propriétaire
(« Oui, corrige »). Un achat de 40 000 F, 15 000 F versés, annulé par un
avoir : on ne devait plus rien (D63, point 4), mais la liste proposait
« Reste 25 000 F » et l'argent sortait du tiroir.

1. **Une facture fournisseur est soldée quand ce qui a été payé et ses
   avoirs non remboursés la couvrent** (`coeur::annulations::reste_a_payer`).
   Son reste est 0 dans la liste, sur le papier et sur le reçu ; le bouton
   disparaît avec lui.
2. **Le serveur refuse de payer une facture soldée par son avoir**, sans
   rien écrire. Un règlement global du fournisseur ne s'y pose plus : il va
   sur la facture réellement due.
3. **La dette du fournisseur ne change pas d'un franc** : elle additionnait
   déjà la facture et son avoir. Le relevé garde les deux lignes.
4. **Un seul script d'impression** pour tous les papiers
   (`SCRIPT_IMPRESSION`, dans `lib/impression.ts`) : il ferme la fenêtre
   après l'impression ou « Annuler ». `verifier:papiers` refuse un papier
   qui aurait le sien.

5. **Un achat rendu en partie ne demande que la différence** — tranché par
   le propriétaire le 26/12/2026 (« oui, la liste doit proposer 30 000 F »,
   pour 40 000 F achetés et 10 000 F rendus en avoir). La liste, le papier,
   le reçu, l'historique de la fiche et les factures ouvertes disent le même
   reste ; un règlement global n'y met que cette différence. Un retour
   remboursé en argent ne le baisse pas.
6. **Décidé en codant** : un règlement qui vise cette facture et dépasse ce
   reste est refusé, avec le montant à payer. Sans avoir, rien ne change :
   le trop-payé reste une avance. La facture passe « Payé » quand ce qui
   restait est payé, avoir déduit.
7. **La ligne de l'avoir ne montre que ce que sa facture n'a pas pris**
   (demande du propriétaire, le même jour : « corrige aussi la ligne de
   l'avoir ») : 0 dans l'exemple, 5 000 si 35 000 F étaient déjà payés, tout
   si la facture était payée en entier ou annulée. Plusieurs retours : le
   plus ancien est déduit d'abord. Le reste de la facture et ces crédits
   font ensemble la dette. Le relevé, qui additionne, garde les deux lignes
   entières (point 3).

---

## D71 — Neuf défauts trouvés en suivant la journée d'une boutique (26/12/2026)

Trouvés après la revue, en préparant le Gescom simplifié ; aucun lot ne les
visait (le 7 était dans sa liste, E4, et dans aucun lot). Demande du
propriétaire : « oui corrige les neuf défauts sur une branche à part ».

1. **Un retour ne rouvre pas une vente déclarée perdue.** Il est accepté,
   la marchandise revient vraiment ; la vente reste irrécouvrable tant
   qu'il reste du perdu, `payee` si tout est éteint
   (`coeur::etats::statut_apres_retour`). Sur une vente annulée, il est
   refusé (`coeur::etats::retourner`).
2. **Un retour ne se fait qu'une fois**, comme la vente (D67, point 9) :
   une clé par geste. Elle est l'identifiant du premier article rendu, les
   suivants s'en déduisent (clé + rang) — sans colonne de plus. Le même
   envoi rend la première réponse ; un envoi différent sous la même clé est
   refusé. Le geste sans réponse est gardé hors de la fenêtre, par vente
   (`lib/envoiRetour.ts`) : la fermer ne le fait pas oublier.
3. **Un chèque retrouve le paiement qu'il a fait** : l'écran n'envoie que la
   vente. À l'enregistrement, le paiement par chèque du même montant que
   personne ne réclame ; au rejet d'un chèque d'avant, seulement celui écrit
   avec la vente.
4. **Employé et caissier encaissent une dette** avec le droit qu'ils ont
   déjà (`paiements:creer`, commande `enregistrer_paiement`). Aucun droit ne
   change.
5. **La facture d'une vente du cahier porte le jour de la vente** ;
   `cree_le` garde la saisie. Le numéro reste dans la série de l'année de
   saisie, comme pour une pièce antidatée à la main. Les factures déjà
   émises ne bougent pas.
6. **Un achat comptant se paie en espèces, Orange Money ou Moov Money.** Le
   « toujours espèces » était écrit dans le code, sans décision du
   propriétaire. Espèces reste proposé d'office.
7. **La fiche client lit ses créances par l'identifiant**, jamais par le nom.
8. **Annuler un achat se fait dans une fenêtre à trois issues**, dont « Ne
   rien annuler ». Dans la fenêtre Tauri, `window.confirm` rend une promesse,
   toujours vraie sans `await` : le geste partait avant la réponse. Il est
   interdit dans `src/` (`lib/encaissement.test.ts`), et `confirm` ou `ask`
   sans `await` aussi.
9. **Les journaux comptables ne prennent plus un retour pour de l'argent
   reçu** : la dette éteinte va au débit des retours (701) ; l'argent rendu
   sort de la trésorerie, le complément d'un échange y entre ; un avoir
   accordé puis remboursé va en 7019. Sur une vente annulée, ils soldent le
   client. **À montrer au comptable.**
10. **Le caissier a le droit « Gérer les chèques »** — tranché par le
    propriétaire (« lui donner le droit »), après avoir lu le risque : il
    peut aussi marquer un chèque encaissé ou rejeté. Un chèque pris à la
    vente ne se perd plus. Bases installées comprises, une seule fois : le
    patron qui le retire ne le voit pas revenir. L'employé ne l'a pas
    (« Non, caissier seul »).

Tests : `neuf_defauts_base`, `lib/envoiRetour.test.ts`,
`lib/encaissement.test.ts`. Aucun test existant modifié.

**Reste nommé** : ALERTES, « Trouvé le 26/12/2026 en corrigeant D71 ».

---

## D73 — Un mot de passe oublié (26/12/2026)

Le propriétaire, enfermé dehors par son propre mot de passe : « on doit
pouvoir reinitialiser le mdp », puis « Oui, ajoute-les » au code de secours et
à la remise par le patron. (D72 est Gescom simplifié, sur sa branche.)

1. **Un vendeur** : qui gère les comptes (`utilisateurs:gerer`) lui remet un
   mot de passe provisoire, en redonnant le SIEN (un écran laissé ouvert ne
   suffit pas) ; ses sessions se ferment. Tant que la personne n'a pas choisi
   le sien, le serveur refuse ses écritures (`doit_changer_mdp = 2`) : une
   vente porterait son nom, faite par qui le lui a donné. Le choisir ferme les
   autres sessions.
2. Un compte sans tous les droits ne remet pas celui d'un compte qui les a,
   fût-ce dans UN dossier : il entrerait à sa place. Le superadmin ne se remet
   pas de l'écran.
3. **Le patron** : un **code de secours** sur papier, 80 bits, donné à
   l'assistant ou créé dans Paramètres → Utilisateurs contre son mot de passe.
   `POST /secours`, sans session, n'en ouvre pas. Il sert une fois ; le geste
   rend le suivant. Un code neuf est **en attente** jusqu'à « Je l'ai écrit » :
   d'ici là l'ancien papier vaut encore, et le tableau de bord rappelle qu'il
   en manque un. « Patron » : tous les droits, sans dossier qui le limite
   (C-2) ; il cesse de valoir si la personne ne l'est plus ou est désactivée.
4. **Pas de simple bouton** : avec un seul ordinateur, le vendeur est devant
   le même écran que le patron et prendrait son compte.
5. **Plus de code** : `gescom-serveur --mot-de-passe IDENTIFIANT`, devant la
   machine, jamais par HTTP (comme `--promouvoir`, D6). Remettre un mot de
   passe, ici ou par un autre patron, éteint le code : le papier perdu ne
   rouvre pas le compte. Sans `--base` : celle de Gescom Serveur s'il est
   installé, même absente ; jamais l'ancienne base du poste ni une base neuve.
6. Le code vit haché dans `config_app` (`secours:<utilisateur>`) : pas de
   colonne neuve. Refus identique quel que soit le motif. Tout est au journal.

**Limite connue** : sur un poste seul sans Gescom Serveur, qui sait taper une
commande dans la session Windows du patron peut lancer `--mot-de-passe` (comme
`--promouvoir` avant). Une session Windows à part pour le vendeur l'empêche.
Une restauration ramène les mots de passe et les codes du jour de la copie.

Tests : `secours_base`, `coeur::secours`, `routes`.

---

## D74 — Une vente soldée le dit partout ; les journaux suivent la marchandise rendue (28/12/2026)

« Oui, corrige » du propriétaire, sur trois défauts nommés dans ALERTES. Les
deux premiers sont ici ; l'échange est D75.

1. **Ce qui solde une vente solde sa facture** : un retour qui éteint la dette
   et un avoir qui paie passent la pièce à `paye`
   (`creances::solder_piece_sur`), comme un règlement. Avant, elle restait
   « émis » avec 0 F de reste, dans les impayés et les retards.
2. **Les impayés et les retards ne prennent plus une facture dont la vente est
   `payee`** : une facture restée « émis » avant la correction en sort aussi,
   sans qu'une ligne soit réécrite. Le tableau de bord aussi.
3. **La liste des créances perdues ne montre que ce qui est encore perdu.** La
   ligne `creance_irrecouvrable` reste en base ; une vente soldée, rouverte
   puis perdue de nouveau garde UNE ligne : la perte ne compte pas deux fois.
4. **Journaux, la TVA d'un article rendu** : 4431 au débit, retours (701) au
   crédit, dans VT, le jour du retour (D53) — même quand l'avoir ne sert que
   plus tard. Même lecture que le rapport TVA (`rapports::retours_taxes_sur`) :
   les deux disent le même chiffre. L'échange n'en sort pas (D53).
5. **Journaux, la marchandise rendue au fournisseur** : 401 au débit, retours
   aux fournisseurs (601) au crédit, dans AC, valorisée comme l'achat l'a été
   (les mouvements de stock) : un achat annulé ne laisse rien. L'argent qu'il
   rembourse entre en trésorerie, au crédit du 401, dans RG. Une marchandise
   rendue sans facture (D42) n'a jamais été un achat : elle ne s'écrit pas.
6. **Journaux, l'achat reçu par un bon de réception s'écrit enfin** : le bon
   fait entrer le stock sans prix et la facture ne refait pas entrer la
   marchandise, AC n'avait donc rien. Il se lit sur la facture validée.
   Sans cela, son retour s'écrivait seul.
7. **Une facture d'achat saisie dans Pièces en cartons ou en sacs note le prix
   de l'unité de base** (stock et `dernier_prix_achat`), comme l'écran Achats :
   elle notait celui du sac comme prix du kilo. Les factures déjà validées
   ainsi gardent leur mauvais prix (ALERTES).

**À montrer au comptable** (points 4 à 6). Rien n'est stocké : les journaux
des mois passés changent aussi à la relecture ; un fichier déjà donné au
comptable ne correspond plus s'il contenait un de ces retours.

Tests : `soldes_journaux_base`. Aucun test existant modifié.

---

## D75 — L'article pris en échange est une vraie vente (28/12/2026)

Le propriétaire, à la question « est-ce que le pantalon pris en échange doit
devenir une vraie vente ? » : « oui, le pantalon devient une vraie vente ».
Avant, il n'était dans aucune vente : ni repris, ni échangé. Remplace D53
point 5 et D41 point 7 pour les échanges faits depuis.

1. **L'article rendu est un retour comme un autre** : il sort du chiffre, de
   la TVA et de la commission, le jour de l'échange.
2. **L'article pris est une vente de ce jour**, au prix de référence TTC et au
   taux de l'article, avec sa facture (« Pris en échange »). Il peut être
   remboursé ou échangé à son tour.
3. **La valeur rendue paie cette vente** ; plus cher, le client ajoute ; moins
   cher, le reste lui revient (argent dans la limite du versé, sinon avoir).
   Caisse et stock bougent comme avant.
4. **La dette suit** : elle s'éteint sur l'ancienne vente (D33) et passe sur la
   nouvelle. Le client doit le même total qu'avec l'ancienne règle. Le plafond
   de crédit ne se juge pas : la dette existait.
5. **Ce qui a été payé avec un avoir ne devient jamais de l'argent** (D15),
   même en passant par un échange : la part « avoir » se reporte comme telle,
   et d'abord.
6. **Un paiement défait après coup** (chèque de la chemise rejeté, règlement
   annulé) rouvre la dette de la première vente. Si l'article pris revient, sa
   valeur éteint d'abord cette dette-là : rien ne sort pour de l'argent jamais
   entré (`retours::eteindre_dette_d_origine_sur`, qui remonte d'échange en
   échange). Et ce qui a été reporté ne vaut que ce que la première vente a
   vraiment reçu (`coeur::calcul::report_effectif`) : l'ordre des retours ne
   change pas ce que le client reçoit, et un avoir ne devient pas des espèces.
7. **Une créance perdue le reste** en changeant de vente (D71), et l'échéance
   de la facture suit la dette. L'ancienneté, elle, repart du jour de
   l'échange : la relance de plus de 30 jours aussi.
8. **L'argent reçu ne se compte qu'une fois** : le mois, les magasins, les
   passants et le pied de Pièces écartent la valeur reportée ; la facture la
   dit « Article rendu en échange », la fiche client « Échange », sans reçu.
9. **Les échanges d'avant gardent leur règle** (`retour.mode_resolution =
   'echange'`, hors du chiffre) ; les nouveaux portent `'echange_vendu'`.

**Sans colonne de plus** (choix fait seul) : la valeur reportée est un avoir
consommé en naissant — une ligne `avoir` (`retour_id` d'où elle vient,
`vente_utilisation_id` qu'elle paie, `origine` `'echange'` pour l'argent,
`'echange_avoir'` pour l'avoir) et un paiement `mode = 'avoir'`, `origine =
'echange'`. Ce qui en est repris (point 6) : `'echange_repris'` et
`'echange_avoir_repris'`, mêmes liens. Tout ce qui compte l'argent encaissé écarte déjà les paiements par
avoir ; `retours::versements_sur` relit la part argent comme de l'argent. Ce
paiement ne s'annule pas. L'identifiant de la nouvelle vente se déduit de la clé
du geste (le premier retour moins un) : un renvoi retrouve tout (D71).

Tests : `echange_vente_base` — dont `aucun_franc_ne_se_cree_ni_ne_se_perd`,
des histoires tirées au hasard (`ECHANGE_GRAINES=1-300` en joue plus ; 300
jouées le 28/12) —, `coeur::calcul::tests_partage_echange`. **Tests
existants changés pour suivre la décision** :
`annulations_base::un_echange_sur_une_vente_impayee_ne_rend_rien` et
`l_echange_groupe_suit_la_meme_regle` (la dette se lit sur toutes les ventes du
client, même montant), `retours_chiffres_base::un_echange_ne_bouge_pas_le_chiffre`
et `retours_tva_base::l_echange_ne_sort_pas_de_la_tva` (renommés, nouveaux
montants).
