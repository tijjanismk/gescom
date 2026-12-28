# Alertes

Généré depuis [_genere/carte.json](_genere/carte.json) le 12/09/2026
(214 fichiers), puis vérifié à la main. **À lire avant de corriger quoi
que ce soit** : la moitié des pièges ci-dessous sont des copies qui
semblent vivantes.

> Le script ne voit que les imports statiques. Le pont `invoke("nom")`
> entre React et Rust est une chaîne : les listes croisent donc les deux
> sources (`grep` sur le nom de la commande dans `src/`).

---

## Lisibilité (D46, 29/10/2026)

- ~~Le « jaune sur jaune »~~ **corrigé partout** (43 encadrés, 25 textes,
  boutons) et gardé par `src/lib/lisibilite.test.ts`. **Reste** : les
  verts, rouges et bleus pas passés au crible (rouge 600 et vert 600
  frôlent 4,5:1 sur blanc) ; ni clavier ni zoom 200 % vérifiés.

## Trouvé le 26/12/2026 en faisant D73, pas fait

- **Qui gère les comptes sans avoir tous les droits peut se créer un compte
  patron** (`creer_utilisateur` prend le rôle tel quel ; de même un rôle par
  dossier) : il contourne la règle du gérant de D73. Aucun rôle livré n'est
  dans ce cas ; un rôle fait à la main, si. Règle de droits : au propriétaire.
- **Des connexions fausses en boucle ralentissent toutes les caisses** : bcrypt
  tourne sous le verrou de la base (`/connexion`, `/secours`).

## Trouvé le 26/12/2026 en corrigeant D71, pas fait

- **Un EMPLOYÉ qui vend par chèque n'enregistre pas le chèque** : la
  commande demande `cheques:gerer`, donné au caissier seulement (D71, point
  10). La vente passe, et l'avis l'envoie vers l'écran Chèques, qui n'a pas
  de bouton d'ajout (il manque aussi après une réponse perdue).
- **« Régler » (Clients, fiche client) n'appelle que `regler_creance`** : il
  échoue pour un rôle fait main qui voit les soldes sans gérer les créances.
- **`cheque_recu` n'a pas de dossier** : la liste et ses totaux mêlent les
  chèques de toutes les sociétés.
- ~~Une vente soldée par un retour laisse sa facture « émis »~~ **corrigé le
  28/12 (D74)**, la créance perdue puis soldée aussi.
- ~~L'article pris en échange n'est dans aucune vente~~ **corrigé le 28/12
  (D75)** ; celui d'un échange d'avant reste sans vente.
- **Journaux comptables** : l'avoir né d'une facture annulée puis utilisé
  compte la vente à zéro ; un avoir accordé puis UTILISÉ va aux retours (701)
  alors que remboursé il va en 7019. (TVA rendue et retours aux fournisseurs :
  **corrigés le 28/12, D74**.)
- **Les factures d'achat en cartons ou en sacs validées dans Pièces avant le
  28/12** gardent le prix du carton comme prix de la pièce : stock trop cher,
  marge fausse, jusqu'au prochain achat de l'article. À corriger article par
  article (prix d'achat), rien ne le fait tout seul.
- **Le cahier du jour ne montre pas l'achat reçu par un bon de réception** :
  il lit les mouvements `achat` du stock, le bon n'en écrit pas. Les journaux
  comptables, eux, le lisent sur la facture (D74).
- **Aucun plafond de remboursement par défaut** : un vendeur rembourse sans
  limite tant que le patron n'en règle pas un.

## Trouvé le 24/12/2026 en faisant le lot 0 (D59), pas fait

- **Une base réglée mais introuvable naît vide.** `serveur.json` se lit,
  mais désigne un disque débranché ou un dossier renommé : le serveur crée
  la base au lieu de le dire. Le script de mise à jour, lui, s'arrête.
- **G11 reste** : sur un poste seul, `mettre-a-jour-poste.ps1` demande de
  fermer Gescom alors que c'est son serveur, sans fenêtre, qui tourne.
- `journal.annule_paiement_id` : colonne de `schema.sql` sans usage.
- **Compiler la fenêtre fausse les tests du serveur.** `cargo test
  --package gescom` recopie `binaires/gescom-serveur…exe`, souvent vieux
  et livré, sur `target/debug/gescom-serveur.exe` : `routes`, `reprise`…
  jugent alors l'ancien code, et ce programme-là ignore
  `GESCOM_DONNEES` et `GESCOM_SERVEUR_JSON` : il ouvre les VRAIS dossiers
  du poste. Tester le serveur avant la fenêtre ; sinon effacer ce fichier
  et recompiler. Ne jamais lancer `target/debug/gescom-serveur.exe` à la
  main après avoir compilé la fenêtre.

## Un chiffre, à partir du 25/12/2026 (D67)

- Total d'une pièce, créance, valeur du stock, caisse : lire
  `coeur::pieces::totaux`, `creances::ouvertes[_sur]`,
  `coeur::stock::valeur`, `caisse::lire_resume_caisse[_sur]`. Ne pas
  refaire la somme en SQL : `chiffres_base` compare les écrans.
- Une quantité vendue ou rendue est dans l'unité de VENTE ; un prix
  d'achat, dans l'unité de BASE. Multiplier par `unite_vente.facteur`.
- Une ligne de facture peut donner deux `ligne_vente` du même article.

## Un papier imprimé, à partir du 25/12/2026 (D65)

- Il se fabrique dans `src/lib/generer*.ts`, chaque texte passe par `esc`
  de `lib/impression.ts`, et il a son exemple dans
  `outils/papiers-exemples.ts`. Vérifier : `npm run verifier:papiers`.
- La console du serveur ne connaît ni `innerHTML` ni `onclick=` : sa
  politique de sécurité bloquerait le second.

## Une commande qui lit, à partir du 25/12/2026 (D64)

- Elle a une règle dans `coeur::lecture::regles`, ou sa raison dans
  `LECTURES_OUVERTES`. Sinon `chaque_lecture_est_classee` échoue.
- Une clé masquée arrive à `null` : l'écran l'affiche « — », et ne la
  remplace pas par 0 (`?? 0`).

## Une commande qui écrit, à partir du 25/12/2026 (D62)

- Elle va dans `dossiers::date_d_ecriture` (elle date une opération) ou
  dans `dossiers::ECRITURES_SANS_DATE`. Sinon
  `chaque_ecriture_a_sa_garde_d_exercice_ou_son_exemption` échoue.
- Une ligne qui porte une unité relit son facteur et son prix par
  `noyau::unites` : ce que le poste envoie ne se croit pas.

## Reporté le 28/10/2026 (décision du propriétaire)

- **Deux dossiers n'ont pas chacun leur société.** `parametres_societe`
  est une ligne pour toute l'installation (37 lectures) : un second
  dossier imprime l'en-tête du premier. Le plan multi-société voulait
  que « l'en-tête change ». Avec : créer un nouveau dossier par le même
  assistant que la boutique (société, dates, réglages, accès), et la TVA
  des articles — communs aux dossiers — qu'un dossier sans TVA devrait
  ramener à 0 à la vente. « On laisse pour cette version » (D45).

## Trouvé en v3

- ~~**Le mode « caisse par utilisateur » casse tout encaissement.**~~
  **Retiré le 27/10 (lot C)** : `definir_mode_caisse` refuse `true`
  (`MODE_CAISSE_INDISPONIBLE`), une base qui porte `'1'` se comporte en
  un tiroir par dossier (D46). L'en-tête de `caisses.rs` dit comment le
  reprendre un jour (passer `auteur::courant()`, une session par
  personne).
- ~~`lire_lignes_piece` rend les prix d'achat~~ **corrigé le 27/10 (lot
  C)** : `coeur/lecture.rs` masque les totaux d'une pièce fournisseur
  sans `achats:lire_prix` ni `achats:creer`.

## Trouvé le 25-26/10/2026

Tous faits le 27/10 par les lots A à E (voir JOURNAL) :
~~colonne « suivre le stock » de l'import CSV~~ (lot D, une valeur qui
changerait le suivi d'un article existant refuse la ligne) ;
~~article non suivi muet dans les achats~~ (lot C, « stock non suivi ») ;
~~doublons de passants~~ (lot D, « Rattacher à un client », la fiche de
passage désactivée, `piece_commerciale.tiers_code` figé) ; ~~nom figé
côté fournisseur~~ (lot D) ; ~~la fenêtre ouvre `gescom.db`~~ (lot E :
plus de `setup`, les façades `Connection` refusent toutes au même
endroit, `REFUS_SANS_BASE`) ; ~~CSP de `tauri.conf.json`~~ (lot A, D39 :
la plage 40000–40100).

- ~~**Le grand nettoyage des façades `Connection`**~~ **fait le 25/12**
  (lot 9 de la revue, D69) : une commande n'a plus qu'une version.
- ~~**`postgres_amorcage::le_compte_limite_ne_voit…`** échoue sur ce poste~~
  **corrigé le 27/10** : le test accepte le refus en anglais comme en
  français (`lc_messages`) ; `postgres_amorcage` 22/22 sur `gescom_test`.
- **Banc** : sous Windows, `window.__TAURI_INTERNALS__.invoke` est
  verrouillé — les boîtes natives s'interceptent par les requêtes
  `ipc.localhost` (`pw.mjs::boitesMuettes`) ; lancer `lancer.ps1` avec
  sa sortie redirigée vers un fichier, jamais dans un tube.

## Trouvé le 27/10/2026 en relisant, pas encore fait

- ~~**Le 1er janvier 2027, plus aucune vente.**~~ **Fait le 27/10** :
  l'avis de fin d'exercice au tableau de bord (orange dans le mois, rouge
  les 7 derniers jours ; « prolonger » pour le patron, « prévenir le
  patron » pour les autres) et D38 (prolonger jusqu'à 5 ans, couper,
  clore seulement un exercice terminé). Reste à voir à l'écran.
- ~~**Une horloge qui recule.**~~ **Fait le 27/10 (lot C)** : plus de
  5 min de recul sur la dernière écriture → toute écriture refusée
  (`HORLOGE_RECULE`), lectures libres ; Paramètres → Horloge pour le
  seul cas d'une heure réglée en avance puis corrigée (`confirmer_horloge`,
  au journal). **Limite** : `changer_mot_de_passe` est une écriture,
  donc bloqué pendant l'alerte.
- **Smart App Control chez le client.** La fenêtre n'est pas signée et le
  serveur l'est par un certificat auto-signé : SmartScreen se contourne,
  Smart App Control (Windows 11 neuf) bloque sans recours sauf à le
  désactiver. Ce poste de développement en souffre déjà (4551).
- ~~**CSP confirmée**~~ **Corrigé le 27/10 (lot A, D39)** : `connect-src`
  énumère les ports 40000–40100, et rien d'autre (`tests/plage_de_ports.rs`).
- **Le serveur embarqué peut être vieux.** `src-tauri/binaires/` (ignoré
  par git) gardait un `gescom-serveur` du 20/09 ; chaque construction de
  la fenêtre le recopie dans `target/<profil>/gescom-serveur.exe`, sans
  erreur. **Toujours `outils/preparer_serveur.ps1` avant `tauri build`**,
  et construire `gescom` AVANT `gescom-serveur` en débogage (le banc le
  fait).
- **Duplicata, les limites assumées** : une impression annulée ou
  « enregistrée en PDF » consomme l'original (le bouton du patron
  rattrape) ; une facture POS retouchée (note, échéance) après sa
  première impression sort en duplicata avec un texte qui diffère de
  l'original.
- ~~**Le banc `monoposte -Neuf` efface la base d'essai à la main.**~~
  **Séparé le 27/10 (lot E)** : l'essai à la main a son dossier
  (`outils/banc/essai-main.ps1`, `.travail/essai-main/`, port 40050,
  `-Neuf` met de côté au lieu d'effacer) ; chaque dossier porte une
  marque `.proprietaire` et `lancer.ps1` refuse ce qui n'est pas à lui.
  **À faire à la main** : `.travail/monoposte` n'a pas de marque, donc
  le banc monoposte le refuse — vérifier la copie dans `essai-main`,
  puis le déplacer ou l'effacer.

## Trouvé le 27/10/2026 pendant les lots, pas encore fait

- ~~**Rapport TVA** : la TVA des marchandises rendues reste collectée~~
  **Fait le 01/11 (D53)** : rapport TVA et résumé de Chantiers nets de
  la TVA rendue, au prorata de `retour.quantite`, à la date du retour
  (`coeur::tva`, cumul par ligne) ; ~~cahier du jour et CA par magasin~~
  nets des retours, leur encaissé sans la dette éteinte.
  **Limite** : les journaux comptables (E-3) ne passent toujours pas
  d'écriture de retour (701/4431 contre 411) — leur VT ne colle plus au
  CA net du cahier un jour de retour.
- ~~**Relevé client imprimé** : « Payé » compte la dette éteinte par un
  retour ; une ligne `retour` garde « Reçu » et « Annuler »~~ **Fait le
  01/11 (D53)** : colonne « Rendu » sur le relevé (et les impayés du
  cahier) ; la ligne `retour` n'a ni reçu ni annulation, et le serveur
  refuse les deux (avant, « annuler avec remboursement » sortait du
  tiroir de l'argent jamais versé).
- ~~**Une facture réglée en partie par avoir** imprime cette part comme
  due~~ **Corrigé le 01/11** : `total_paye` compte l'avoir, le papier a
  sa ligne « Réglé par avoir » (`totaux.regle_par_avoir`).
- ~~`lire_etat_dette_fournisseur` compte une facture fournisseur encore en
  **brouillon** comme une dette~~ **Corrigé le 01/11**, et partout où la
  dette fournisseur se lit ou se répartit : un règlement global
  s'imputait aussi au brouillon et le passait en « emis » sans
  validation. **Reste** : une FAF brouillon passée ainsi en « emis » ou
  « paye » avant ce jour le reste, sans que son stock soit entré (rien
  ne la repère).
- ~~**Import CSV** : un en-tête présent mais incomplet retombe sur les
  positions v1.3~~ **Corrigé le 01/11** (articles et fournisseurs) : un
  en-tête se lit par ses noms ; colonne inconnue, en double ou exigée
  manquante → fichier refusé, rien d'écrit.
- ~~Le reçu d'une vente **sans** pièce lit la fiche cliente
  d'aujourd'hui~~ **Corrigé le 01/11** : `vente.client_nom` /
  `client_code`, figés au renommage, à la promotion et au rattachement
  (comme les pièces, D35).
- ~~**Paie, questions de D41**~~ **tranchées et codées le 28/10 (D42)** :
  case « pris dans le tiroir », l'avance étalée et datée, la commission
  sur l'encaissé, l'ITS à la main. **Restent** : ~~l'étalement compte par
  paie (un journalier à la quinzaine rembourse deux fois par mois)~~ ;
  ~~une vente annulée après une commission déjà versée ne se reprend pas
  (comme avant)~~ — **corrigés le 01/11 (D56)** : la mensualité par mois
  civil, la commission reprise sur la fiche suivante ; reste nommé : une
  vente annulée après la dernière fiche d'une personne partie ne se
  reprend pas (plus de fiche suivante) ; les écrans d'Équipe jamais vus dans la vraie fenêtre. Le banc `f2-personnel` a changé
  (« Confirmer le retour ») ; les écrans d'Équipe n'ont pas été vus.
- **D40, limites assumées** : un service relancé trop souvent dans la
  journée attend 30 puis 60 s (la règle de relance de D12) ; le raccourci
  « Console du serveur » garde le port de l'installation (la fenêtre
  Gescom Serveur, elle, suit `serveur.json`) ; un `serveur.json` créé par
  un serveur lancé à la main fait sauter la page de configuration de
  l'installeur. ~~Le test `un_serveur_rallume_chaque_matin…` a vu une fois
  un `…db-journal` pendant que `VACUUM INTO` écrivait~~ **rendu patient
  le 01/11 (D57)** : il attend que `/sante` annonce la copie, posée
  seulement après `VACUUM INTO` et sa relecture.
- ~~`MANUEL.md` parle encore de 7300~~ (corrigé le 28/10 avec le guide
  d'installation) ; ~~`p6-role-caisse.mjs` lance un serveur sur 7301~~
  **40090 le 01/11** ; ~~le commentaire de `LOCALES` dans `pont.ts`
  parle encore d'une base locale~~ **corrigé le 01/11**. Reste hors
  plage : `outils/caisse_pg.py` vise `127.0.0.1:7301` par défaut.

## Trouvé le 28/10/2026 en écrivant le guide d'installation, pas encore fait

Relevé dans le code (non essayé en vrai) ; le guide et les manuels le
disent aux utilisateurs en attendant.

- ~~**Désinstaller la caisse peut effacer la base d'un poste unique**~~
  **fait le 01/11 (D54)** : la case du modèle de Tauri est créée
  invisible et son état remis à 0 par `NSIS_HOOK_PREUNINSTALL`
  (`src-tauri/nsis/donnees_gardees.nsh`, prouvé dans le modèle rendu par
  makensis) ; même chose pour Gescom Équipe (son empreinte de poste).
  Gescom Serveur n'effaçait déjà rien. **Pas vu** sur une vraie
  désinstallation (TESTS-MANUELS L13-L15).
- ~~**Installer Gescom Serveur sur un poste unique qui a des données**~~
  **fait le 01/11 (D54)** : l'installeur propose de copier la base du
  poste (`gescom-serveur --reprendre`, `noyau/src/reprise.rs`, copie
  vérifiée, l'originale gardée, marque `reprise.json` et garde-fou).
  Tests `reprise_base` 8 et `serveur/tests/reprise.rs` ; **boîtes de
  l'installeur pas vues** (TESTS-MANUELS L1-L12).
- ~~**`--restaurer` sans `--base`**~~ **fait le 01/11 (D54)** : sur un
  ordinateur qui a `serveur.json`, refus qui nomme les deux bases.
- ~~**L'écran de connexion n'a pas de lien vers le réglage du réseau**, et
  Paramètres → Réseau demande d'être connecté : une caisse qui ne trouve
  plus son serveur (port changé, IP changée) est coincée sans technicien.
  La console de D40 conseille pourtant « Paramètres → Réseau → Rechercher
  le serveur ».~~ **Fait le 01/11 (D55)** : « Réglage du serveur » sur
  l'écran de connexion d'une caisse d'un autre poste (rechercher ou
  taper, essayée avant d'être enregistrée), et « Le serveur ne répond
  pas à … » avec Réessayer. La console de D40 renvoie à ce lien.
- ~~**Gescom Équipe sur un poste sans caisse** ne peut pas recevoir
  d'adresse (elle lit le `poste.json` de la caisse, sinon 127.0.0.1:40000).
  L'écran « Gescom Équipe a besoin du serveur Gescom » (`AppEquipe.tsx`)
  ne s'affiche jamais (le mode vaut toujours « poste ») et son texte est
  périmé.~~ **Fait le 01/11 (D55)** : Équipe garde son adresse dans
  `equipe.json` (elle passe devant la caisse), réglée par le même lien ;
  l'écran mort est retiré, la connexion dit quand le serveur ne répond pas.
- ~~`outils\parefeu.ps1` n'est pas livré, alors que des messages y renvoient ;
  le message de `--compte-limite` dit « dans poste.json » ;
  `GESCOM_PG_SAUVEGARDE` lu par le service LocalSystem : non vérifié.~~
  **Fait le 01/11 (D54)** : les messages (serveur, console, caisse)
  disent « (ré)installer Gescom Serveur » et la ligne `netsh` exacte
  (testée contre l'installeur) ; `--compte-limite` nomme la clé `base`
  de `serveur.json`. `GESCOM_PG_SAUVEGARDE` : **vérifié dans le code**
  (`std::env::var` dans le processus du service) — le service ne voit
  que les variables **système** connues au démarrage de Windows : `setx
  /M` puis redémarrer l'ordinateur, dit par le message et le guide
  (comportement de Windows documenté, **pas essayé** ici). Une variable
  `Environment` posée sur le service serait effacée à chaque mise à
  jour (l'installeur supprime et recrée le service).
- ~~`ListePassages.tsx:242` dit encore que les factures gardent « Client de
  passage »~~ **corrigé le 01/11** : elles gardent le code.
- ~~Droits : « passer en client ordinaire » demande `clients:modifier`~~
  **D57, 01/11** : `clients:creer`, le caissier le peut ; rattacher reste
  `clients:modifier`. ~~Un employé peut décocher « Suivre le stock » à la
  création~~ (en fait, le serveur refusait toute création dans
  Paramètres à l'employé) **D57** : il y crée avec `articles:creer`, la
  case grisée sans `parametres:modifier`, que le serveur exige pour un
  article créé non suivi. **Reste** : l'employé crée mais ne retouche
  pas (unités, seuil, catégories demandent `parametres:modifier`).

### Trouvé le 01/11/2026 en faisant D54, pas fait

- **`serveur.json` se lit par tous les comptes** de la machine : les
  droits par défaut de `C:\ProgramData` donnent la lecture à
  `BUILTIN\Utilisateurs` (vérifié par `icacls`). L'installeur promettait
  « lisible par les administrateurs seulement » : texte corrigé (page de
  configuration, guide). Le protéger (`icacls`) casserait la fenêtre
  Gescom Serveur et la caisse du poste, qui lisent le port dans ce
  fichier sous le compte de l'utilisateur : **choix au propriétaire**.
  Même remarque pour la variable système `GESCOM_PG_SAUVEGARDE`.
- **L'installeur d'Équipe est en anglais** : `equipe/tauri.conf.json`
  n'a pas `"languages": ["French"]`.
- **Le poste qui a refusé la reprise (ou n'avait rien)** garde son
  raccourci de démarrage : si le service quitte 40000 (port changé dans
  la console), ce serveur-là prend 40000 sur la base du poste, et la
  caisse du poste, qui retient 40000, s'y branche. Pas de marque dans ce
  cas (rien n'a été repris) ; à régler avec D24/D39.
- **La reprise ne voit que le compte qui installe** : un technicien qui
  donne son propre mot de passe administrateur ne trouve pas la base du
  commerçant (`$APPDATA` est le sien). Dit dans le guide, commande à la
  main.
- Corrigé en passant : `installeur_serveur.nsi` était lu par makensis en
  **ACP** (pas de BOM) — ses « » et accents sortaient faux ; il a
  maintenant un BOM UTF-8 (« Processing script file … (UTF8) »).

## Ce que la revue du 23/09/2026 a corrigé (branche `correctif/revue-v2`)

Trois règles, qui valent pour tout ce qui s'écrit ensuite :

⚠️ **L'auteur vient de la session, jamais du rôle** (D26). Ne jamais
retrouver « qui » par `WHERE role = ? LIMIT 1` : passer par les aides
`argent::id_utilisateur_*` / `comptoir::auteur_courant`, qui lisent
d'abord `noyau::auteur::courant()`. **Une nouvelle route authentifiée
du serveur pose `auteur::poser(&appelant.utilisateur_id)`** avant
d'appeler le noyau, comme `/rpc`, `/sauvegarde` et `/entretien`.
L'auteur vit sur le FIL de la requête : ne pas déléguer une écriture à
un autre fil sans le reposer.

⚠️ **Le serveur juge la saisie** (D27). Une commande qui reçoit un
montant, un mode de paiement, une quantité, un prix ou une remise
appelle [coeur/saisie.rs](../src-tauri/noyau/src/coeur/saisie.rs)
— l'écran ne protège rien, la commande s'appelle
sans lui. `avoir` n'est pas un mode de paiement.

⚠️ **PostgreSQL : une erreur ignorée avorte TOUTE la transaction.**
Un `let _ = tx.executer(...)` ou un `.ok()` en échec rend les
instructions suivantes muettes et `COMMIT` répond `ROLLBACK` sans
erreur — la vente disparaissait pendant que la commande rendait `Ok`.
`Transaction::valider` vérifie maintenant que la transaction vit
encore et **refuse** sinon (« Rien n'a été enregistré… »). Conséquence :
sur PostgreSQL, une écriture « non bloquante » qui échoue fait échouer
le geste entier. Si elle doit vraiment être facultative, l'écrire
APRÈS `valider()`, hors transaction.

## Ce que la revue du 16/09/2026 a corrigé

Les cinq écarts R1…R5 sont fermés (détail dans [ETAPES.md](ETAPES.md)
§ Revue du 16/09/2026). Deux règles en sont sorties, qui valent pour la
suite : **ce qui écrit plusieurs lignes ouvre une transaction, même dans
un outil d'entretien**, et **une copie de sécurité se prend avant ce
qu'elle protège, pas après**.

⚠️ **Deux dates, deux faits** (17/09/2026) : la date d'une vente, d'une
pièce ou d'un règlement se saisit — le mouvement de caisse, jamais.
L'argent est entré dans le tiroir quand il y est entré, et la caisse se
lit par session. La règle est dans `coeur/dates.rs`, le droit
d'antidater est la permission `pieces:antidater`, vérifiée par le
serveur. Antidater une vente en espèces est la façon de masquer un trou
dans le tiroir : ne pas « simplifier » ça.

⚠️ **L'horloge Windows tique par 15 ms** : deux écritures du même tic
portent le même `maintenant_iso()`. Un `ORDER BY` sur une date seule
n'a pas d'ordre entre elles — départager par `cree_le, id`, et un test
ne lit jamais une ligne par sa position.

⚠️ **Un helper du serveur qui prend le verrou de la base ne s'appelle
pas verrou en main** : `sauvegarde::dossier` relit son réglage par
`Base` et reprend le mutex — c'est l'interblocage du 13/09, corrigé en
calculant le dossier avant de verrouiller. Le mutex n'est pas réentrant.

## Une commande n'a qu'une version (D69, 25/12/2026)

La logique est dans `noyau/src/<module>.rs`, sur `Base`, et nulle part
ailleurs ; le serveur l'enregistre dans `socle.rs`. La fenêtre n'a que
`impression.rs`, `reseau.rs` et `garde.rs`. Une commande s'appelle
`fn_sur_base` ou `fn_sur` : le suffixe reste, sans jumelle.

`rusqlite::Connection` ne se voit plus que dans ce qui est propre au
fichier SQLite : `persistance/*`, `seed.rs`, `sauvegarde.rs`, `reprise.rs`,
`base.rs`, et le démarrage du serveur (`postes`, `sessions`).

## Fichiers orphelins — vérifiés

| Fichier | Verdict |
|---|---|
| [src/components/SelecteurProfil.tsx](../src/components/SelecteurProfil.tsx) | **Mort.** Remplacé par `PageLogin.tsx`. |
| [src/components/ui/table.tsx](../src/components/ui/table.tsx) | **Mort.** Primitive jamais adoptée, 13 fichiers écrivent leur `<table>`. |
| [src/lib/session.ts](../src/lib/session.ts) | **Mort et dupliqué.** La règle des 8 h vit dans `App.tsx`. |
| [src/lib/tauri.ts](../src/lib/tauri.ts) | **Mort.** Ancienne façade typée sur `invoke`. |
| [src/lib/remise.ts](../src/lib/remise.ts) | **Mort.** Le calcul de remise est en Rust. |
| `creer_tiers_test.py`, `generer_catalogue.py`, `nettoyer_imports.py`, `preparer_demo_video.py`, `t_regles.py` | **Vivants, hors application.** Outillage lancé à la main ; `t_regles.py` rejoue les règles du cœur en Python, ce n'est pas un doublon. |

`portes.rs` n'est **plus** orphelin : déclaré dans `lib.rs`, il porte le
catalogue des permissions et `permissions_de_sur` (les deux moteurs).

## Commandes enregistrées, jamais appelées par l'écran

15 sur 193. Déclarées côté Rust, servies par le serveur, aucun `invoke`
dans `src/`. Ne rien supprimer : plusieurs sont des demi-chantiers
volontairement laissés branchés.

```
pieces::annuler_facture_par_avoir     pieces::changer_statut_piece
pieces_pos::modifier_facture_pos      pieces_pos::valider_facture_credit
avoirs::appliquer_avoir_vente         creances::solder_residus_creances
comptoir::lire_clients_avec_creances  chantiers::lire_factures_fournisseur_ouvertes
caisse::lire_depenses_du_jour         caisse::modifier_depense
depots::lire_stock_depot              depots::lire_stock_article_depots
parametres::lire_stocks
pagination::lire_ventes_paginees      pagination::lire_ventes_recentes_paginee
```

Deux qui devaient l'être, faits le 27/10 :
- ~~les deux `pagination::lire_ventes_*`~~ — `lire_ventes_recentes_paginee`
  sert l'écran Retours et la fenêtre de retour de Pièces (lot D) ;
  `lire_ventes_recentes` n'est plus appelée ;
- ~~`creances::solder_residus_creances`~~ — D41 se solde maintenant dans
  la transaction du règlement qui crée le résidu (`creances::solder_residu_sur`,
  lot B) ; la commande reste pour rattraper une base ancienne.

## Fichiers les plus sollicités

Modifier une signature ici casse loin.

| fichier | importé par |
|---|---|
| [noyau/src/coeur/pieces.rs](../src-tauri/noyau/src/coeur/pieces.rs) | 77 |
| [noyau/src/pieces.rs](../src-tauri/noyau/src/pieces.rs) | 74 |
| [src/lib/pont.ts](../src/lib/pont.ts) | 48 — **le** pont vers le serveur |
| [noyau/src/coeur/caisse.rs](../src-tauri/noyau/src/coeur/caisse.rs) | 39 |
| [noyau/src/fournisseurs.rs](../src-tauri/noyau/src/fournisseurs.rs), [chantiers.rs](../src-tauri/noyau/src/chantiers.rs) | 39 |

## Fichiers volumineux

| fichier | lignes | pourquoi |
|---|---|---|
| [noyau/src/pieces.rs](../src-tauri/noyau/src/pieces.rs) | 2 350 | le cycle documentaire |
| [serveur/src/socle.rs](../src-tauri/serveur/src/socle.rs) | 2 410 | une poignée par commande |
| [noyau/src/argent.rs](../src-tauri/noyau/src/argent.rs) | 1 770 | vente, facture, règlement — **ouvrir avant de toucher à l'argent** |
| [noyau/src/achats.rs](../src-tauri/noyau/src/achats.rs) | 1 370 | |
| [src/pages/Pieces.tsx](../src/pages/Pieces.tsx), [Ventes.tsx](../src/pages/Ventes.tsx) | 1 700 | |

## Régénérer

```bash
python <chemin>/carte.py . --json AI_CONTEXT/_genere/carte.json
```

Sous Git Bash, ne pas passer `--alias '@/=src/'` : l'alias par défaut est
le bon, et le shell mange les guillemets. Puis relire ce fichier :
c'est lui qu'on charge, pas le JSON.
