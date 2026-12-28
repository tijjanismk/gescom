# Module : comptabilité (v3, chantier E — D23)

Gescom tient le commerce ; le comptable ressaisissait chaque mois ses
ventes, achats et caisse. Le chantier E pose une **fondation** : le plan
en base, quelle opération va sur quel compte, et des journaux **lus**
(rien n'est stocké — une écriture enregistrée à côté de la vente serait
une seconde vérité).

| Couche | Fichier | Rôle |
|---|---|---|
| Règles pures | [coeur/plan_comptable.rs](../../src-tauri/noyau/src/coeur/plan_comptable.rs) | `SYSCOHADA` (≈130 comptes usuels, classes 1 à 7), `classe`, `parent_de` (plus long préfixe), `valider_sous_compte` |
| Base | [plan_comptable.rs](../../src-tauri/noyau/src/plan_comptable.rs) | `semer_sur` (idempotent, `ON CONFLICT DO NOTHING`), `lire_sur`, `libelle_sur`, `ajouter_sous_compte_sur` (journal `sous_compte_cree`) |
| Migration | `amorcage::migrations_de_donnees` | sème le plan et donne `comptabilite:gerer` au comptable (une fois) — `amorcer` et `serveur::main` (fichier) |
| Affectations (pures) | [coeur/affectations.rs](../../src-tauri/noyau/src/coeur/affectations.rs) | `OPERATIONS` (28 : trésorerie par mode de paiement, ventes, achats, écarts de caisse, dépenses par catégorie), chacune son **défaut** et ses **préfixes** permis ; `cle_tresorerie(mode)`, `cle_depense(categorie)`, `verifier` |
| Affectations (base) | [affectations.rs](../../src-tauri/noyau/src/affectations.rs) | `compte_sur`, `table_sur`, `lire_sur`, `definir_sur` (journal `affectation_modifiee`) — la table `affectation_comptable` (cloisonnée) ne garde que ce qui diffère du défaut |
| Écran | [components/OngletComptabilite.tsx](../../src/components/OngletComptabilite.tsx) | Paramètres → Comptabilité (`comptabilite:gerer`) : le plan par classe, recherche, nouveau sous-compte |

| Journaux (purs) | [coeur/journaux.rs](../../src-tauri/noyau/src/coeur/journaux.rs) | `Ecriture`, `simple` (un montant négatif se contre-passe), `equilibrer` (débit = crédit ou refus), `totaux`, `csv` (point-virgule, `JJ/MM/AAAA`) |
| Journaux (base) | [journaux_comptables.rs](../../src-tauri/noyau/src/journaux_comptables.rs) | `ecritures_sur(du, au, journal)`, `lire_sur`, `csv_sur` — VT (ventes : 411 / 701 + 4431 ; irrécouvrables 6511 / 411), AC (achats `mouvement_stock` : 601 / 401), RG (paiements clients : trésorerie du mode / 411, avoir utilisé ou dette éteinte par un retour : 701 / 411, argent rendu au client : 701 / trésorerie, complément d'échange : trésorerie / 701 — D71 ; fournisseurs : 401 / trésorerie ; achats comptant d'avant le 25/09 sans fournisseur : 401 / trésorerie depuis leur sortie de caisse), CA (dépenses par catégorie / trésorerie ; écarts de clôture 658 / 571, 571 / 758), **PA** (Gescom Équipe, G-4 : fiche validée 661 / 422 + cotisations salariales à l'organisme + retenues saisies 758 ; charges patronales 664 / organisme ; avances retenues 422 / 421 ; fiche remplacée contre-passée le jour de sa rectificative ; versement 422 / trésorerie ; avance donnée 421 / trésorerie, annulée l'inverse ; **trop-versé repris en avance** (28/10, moyen `trop_verse`) 421 / 422 — rien ne sort de la trésorerie, la dette passe des rémunérations dues aux avances —, annulé l'inverse ; **prêt** (D47) : donné 421 / trésorerie comme une avance, retenu 422 / 421 avec les avances de la fiche, remboursé hors paie trésorerie / 421, reste remis 658 / 421). `avec_paie` : PA n'est fabriqué que pour qui a `paie:preparer` **ou** `paie:valider` (28/10 ; le serveur neutralise `avecPaie`, `coeur::lecture`) |
| Écran journaux | [components/JournauxComptables.tsx](../../src/components/JournauxComptables.tsx) | Rapports → Journaux comptables (`rapports:lire`) : période, journal, écritures, totaux « équilibré », Exporter CSV (UTF-8 avec BOM) |

**Rien n'est stocké** (D23) : les écritures se fabriquent à la lecture
depuis les ventes, achats, paiements et la caisse, avec l'affectation du
dossier. Changer une affectation change les journaux passés — voulu :
c'est une présentation, pas un grand livre. D74 (28/12) : la TVA d'un
article rendu sort en VT (4431 / 701) le jour du retour, égale au rapport
TVA ; la marchandise rendue au fournisseur s'écrit en AC (401 / 601,
`achats:retours`) et son remboursement en RG (trésorerie / 401). Pas
encore : OD, TVA sur achats, l'avoir d'une facture annulée puis utilisé.

**Table** `compte_comptable (numero, dossier_id, libelle, classe, parent,
origine, cree_le)`, clé `(numero, dossier_id)`. `dossier_id = ''` : le
plan commun ; sinon un sous-compte du dossier (`4111 Client Coulibaly`).
**Pas cloisonnée** (le commun se lit de partout) : chaque lecture filtre
`dossier_id IN ('', dossier courant)`. Un sous-compte : 4 à 12 chiffres,
classe 1 à 7, un parent dans le plan, jamais un numéro déjà visible.

Commandes : `lire_plan_comptable` (ouverte), `ajouter_sous_compte`,
`lire_affectations`, `definir_affectation` (`comptabilite:gerer`),
`lire_journaux_comptables`, `exporter_journaux_csv` (`rapports:lire` ; PA en plus avec `paie:preparer` ou `paie:valider`). Affectations du groupe **Paie** (G-4) : `paie:salaires` 661, `paie:remunerations_dues` 422, `paie:avances` 421, `paie:retenues` 758, `paie:charges_sociales` 664, `paie:organismes` 431, `paie:prets_remis` 658 (D47) — 35 opérations.

**Affectation** : une opération absente de `affectation_comptable` vaut
son défaut livré — le défaut ne s'écrit jamais, pour qu'une correction
de défaut dans une version suivante profite à qui ne l'a pas touché.
Un compte doit exister (plan ou sous-compte du dossier) et convenir à
l'opération (une vente en `70…`, une trésorerie en `5…`).

Preuves : unitaires (le plan tient debout, parent, sous-compte),
`plan_comptable_base.rs` (4, SQLite, PostgreSQL et compte limité),
banc `e1-plan-comptable.mjs` ; unitaires des affectations (chaque
opération a un compte du plan qui lui convient, chaque mode de
paiement sa trésorerie), `affectations_base.rs` (3, trois moteurs),
banc `e2-affectations.mjs` ; `journaux_comptables_base.rs` (4 : une
journée complète, chaque journal équilibré, ventes = CA du cahier,
chaque opération sur son compte, CSV), banc `e3-journaux.mjs`.
