//! Preparer une base neuve, sur SQLite comme sur PostgreSQL.
//!
//! ## Pourquoi un module a part
//!
//! `persistance` et `seed` parlent rusqlite directement — 739 points
//! d'appel dans le noyau, qui se porteront module par module. Celui-ci
//! passe par [`crate::base::Base`] et fonctionne donc des aujourd'hui
//! sur les deux moteurs.
//!
//! C'est la premiere tranche verticale du portage : creer le schema,
//! poser les roles, creer les comptes. Assez pour qu'une base
//! PostgreSQL neuve devienne utilisable et qu'on puisse s'y connecter.
//!
//! ## Ce que PostgreSQL ne comprend pas
//!
//! `INSERT OR IGNORE` est du SQLite. L'equivalent portable est
//! `ON CONFLICT DO NOTHING`, que les deux acceptent — c'est donc lui
//! qu'on ecrit. Le principe vaut pour tout le portage : quand une
//! forme marche des deux cotes, on l'ecrit une fois.

use crate::base::{Base, Resultat};
use crate::utils::maintenant_iso;
use crate::parametres;

/// Le schema, adapte au moteur.
///
/// `schema.sql` est dialect-neutre depuis l'etape 1 : les deux moteurs
/// l'acceptent. Restent DEUX ecarts de TYPE que SQLite tolere et que
/// PostgreSQL refuse net :
///
/// - `INTEGER` vaut 4 octets en PostgreSQL. Le noyau manipule des `i64`
///   partout — des francs CFA, des quantites, des horodatages — et
///   PostgreSQL refuse de ranger un entier 64 bits dans une colonne 32
///   bits. `BIGINT` leve l'ecart.
/// - `REAL` vaut 4 octets aussi. Les quantites sont des `f64`
///   (2,5 sacs) : `DOUBLE PRECISION`.
///
/// SQLite ignore ces largeurs — elles ne changent donc rien de son
/// cote, et on garde UN seul fichier de schema.
///
/// Les tables seulement : les index viennent apres les colonnes ajoutees
/// (`creer_index`, voir `persistance::schema_en_deux`).
pub fn creer_schema(base: &mut Base) -> Resultat<()> {
    let (tables, _) = crate::persistance::schema_en_deux();
    if base.est_postgres() {
        base.executer_lot(&types_postgres(&tables))
    } else {
        base.executer_lot(&tables)
    }
}

/// Les index de `schema.sql`, une fois toutes les colonnes la.
fn creer_index(base: &mut Base) -> Resultat<()> {
    let (_, index) = crate::persistance::schema_en_deux();
    base.executer_lot(&index)
}

/// Elargit les types entiers et flottants pour PostgreSQL.
///
/// On ne touche qu'aux declarations de colonnes : `CAST(x AS INTEGER)`
/// dans une requete n'est pas concerne, et le remplacer casserait des
/// expressions qui marchent.
fn types_postgres(schema: &str) -> String {
    schema
        .lines()
        .map(|ligne| {
            // Une declaration de colonne finit par une virgule ou une
            // contrainte ; une expression SQL, non.
            if ligne.contains("CAST(") || ligne.trim_start().starts_with("--") {
                return ligne.to_string();
            }
            ligne
                .replace("INTEGER", "BIGINT")
                .replace("REAL", "DOUBLE PRECISION")
        })
        .collect::<Vec<_>>()
        .join("
")
}

/// Y a-t-il un moyen d'entrer ?
///
/// « Vide » ne veut pas dire « aucune ligne » : les migrations posent
/// des roles livres. Compter les roles avait fait croire qu'une base
/// neuve etait deja amorcee, et personne ne pouvait se connecter.
pub fn base_est_vide(base: &mut Base) -> Resultat<bool> {
    let n = base
        .lire_une("SELECT COUNT(*) FROM utilisateur_auth", &[], |r| r.get::<i64>(0))?
        .unwrap_or(0);
    Ok(n == 0)
}

/// Les roles livres et leurs permissions.
///
/// La meme liste que la migration SQLite : les deux chemins doivent
/// produire la meme boutique.
fn roles() -> Vec<(&'static str, &'static str, bool, bool, &'static str)> {
    vec![
        (
            "superadmin",
            "Accès complet, non modifiable. Le compte de secours.",
            true,
            true,
            "[]",
        ),
        ("patron", "Accès complet à la boutique.", true, false, "[]"),
        (
            "employe",
            "Vend, encaisse, crée clients et articles.",
            false,
            false,
            r#"["ventes:creer","paiements:creer","clients:creer","clients:modifier","articles:creer","caisse:mouvementer","pieces:creer","retours:creer"]"#,
        ),
        (
            "caissier",
            "Encaisse, rend la monnaie, enregistre les retours.",
            false,
            false,
            r#"["ventes:creer","paiements:creer","retours:creer","clients:creer","caisse:mouvementer","pieces:creer"]"#,
        ),
        (
            "magasinier",
            "Tient le stock, reçoit et livre la marchandise.",
            false,
            false,
            r#"["articles:creer","stock:transferer","depots:gerer","livraisons:enregistrer","achats:creer"]"#,
        ),
        (
            "comptable",
            "Créances, chèques, TVA, règlements fournisseurs.",
            false,
            false,
            r#"["creances:gerer","cheques:gerer","fournisseurs:regler","avoirs:gerer","chantiers:gerer","journal:lire","achats:lire_prix","rapports:lire","tiers:lire_solde","comptabilite:gerer"]"#,
        ),
    ]
}

/// Les tables et colonnes ajoutees par la v2.
///
/// Elles vivent dans `persistance/v2.rs`, qui parle encore rusqlite.
/// Tant qu'il n'est pas porte, l'amorcage les pose lui-meme — sinon une
/// base PostgreSQL neuve n'a NI poste NI session, et la premiere
/// connexion reseau echoue sur « la relation poste n'existe pas ».
fn tables_v2(base: &mut Base) {
    let pg = base.est_postgres();
    let adapter = |sql: &str| if pg { types_postgres(sql) } else { sql.to_string() };

    for sql in [
        "CREATE TABLE IF NOT EXISTS poste (
            id              TEXT PRIMARY KEY,
            nom             TEXT NOT NULL,
            empreinte       TEXT NOT NULL UNIQUE,
            genre           TEXT NOT NULL DEFAULT 'caisse',
            actif           INTEGER NOT NULL DEFAULT 1,
            dernier_contact TEXT,
            derniere_ip     TEXT,
            cree_le         TEXT NOT NULL,
            modifie_le      TEXT NOT NULL
         )",
        "CREATE TABLE IF NOT EXISTS session_reseau (
            id              TEXT PRIMARY KEY,
            jeton_hash      TEXT NOT NULL UNIQUE,
            poste_id        TEXT NOT NULL REFERENCES poste(id),
            utilisateur_id  TEXT NOT NULL REFERENCES utilisateur(id),
            ouvert_le       TEXT NOT NULL,
            expire_le       TEXT NOT NULL,
            revoque_le      TEXT,
            revoque_par     TEXT,
            derniere_vue    TEXT,
            dossier_id      TEXT
         )",
        // L'atelier de modeles est parti avec la v3 (D17) : ses deux
        // tables aussi, sur les bases qui les ont eues.
        "DROP TABLE IF EXISTS modele_document",
        "DROP TABLE IF EXISTS image_document",
        "ALTER TABLE session_caisse ADD COLUMN poste_id TEXT",
        "ALTER TABLE session_caisse ADD COLUMN utilisateur_id TEXT",
        // Le poste qui a saisi le mouvement — pose par v2.rs cote
        // fenetre, oublie ici. Trouve par tests/schema_commun.rs.
        "ALTER TABLE mouvement_caisse ADD COLUMN poste_id TEXT",
        "ALTER TABLE ligne_piece ADD COLUMN quantite_livree REAL NOT NULL DEFAULT 0",
        // Colonnes que seule une migration de la fenetre (persistance/
        // mod.rs) posait, jamais schema.sql — trouvees en portant
        // `parametres` : `unite_vente.code_barre` (D45) n'existait sur
        // aucune base amorcee par `Base`. Meme famille que `avoir.
        // piece_id` avant elles. Rejouees ici pour les bases deja
        // amorcees ; ajoutees a schema.sql pour les neuves.
        "ALTER TABLE unite_vente ADD COLUMN code_barre TEXT",
        "ALTER TABLE paiement ADD COLUMN annule_paiement_id TEXT",
        "ALTER TABLE paiement_fournisseur ADD COLUMN annule_paiement_id TEXT",
        "ALTER TABLE parametres_societe ADD COLUMN entete_chemin TEXT",
        "ALTER TABLE parametres_societe ADD COLUMN pied_chemin TEXT",
        // La reference du tiers sur une piece : le numero de la
        // facture du fournisseur, qui n'est pas le notre.
        "ALTER TABLE piece_commerciale ADD COLUMN reference TEXT",
        // v3 : le dossier ouvert par la session (NULL = dossier d'origine).
        "ALTER TABLE session_reseau ADD COLUMN dossier_id TEXT",
        "ALTER TABLE session_reseau ADD COLUMN derniere_commande TEXT",
        // Les colonnes que seule la migration de la fenetre posait
        // (persistance/mod.rs), jamais rejouees ici : une base
        // PostgreSQL amorcee avant leur entree dans schema.sql ne les a
        // jamais recues. Trouve chez le proprietaire le 24/09 :
        // l'Historique refusait « la colonne av.piece_id n'existe pas ».
        // Le test `chaque_colonne_de_la_fenetre_est_rejouee_ici` garde
        // les deux listes d'accord.
        "ALTER TABLE ligne_vente ADD COLUMN taux_tva REAL NOT NULL DEFAULT 0.0",
        "ALTER TABLE ligne_vente ADD COLUMN montant_tva INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE session_caisse ADD COLUMN solde_theorique INTEGER",
        "ALTER TABLE session_caisse ADD COLUMN especes_comptees INTEGER",
        "ALTER TABLE session_caisse ADD COLUMN ecart INTEGER",
        "ALTER TABLE session_caisse ADD COLUMN ferme_le TEXT",
        "ALTER TABLE parametres_societe ADD COLUMN logo_chemin TEXT",
        "ALTER TABLE article ADD COLUMN taux_tva_defaut REAL NOT NULL DEFAULT 0.0",
        "ALTER TABLE article ADD COLUMN seuil_alerte REAL",
        "ALTER TABLE vente ADD COLUMN piece_id TEXT",
        "ALTER TABLE mouvement_stock ADD COLUMN fournisseur_id TEXT",
        "ALTER TABLE mouvement_stock ADD COLUMN prix_achat_unitaire INTEGER",
        "ALTER TABLE paiement_fournisseur ADD COLUMN piece_id TEXT",
        "ALTER TABLE avoir ADD COLUMN piece_id TEXT",
        "ALTER TABLE mouvement_caisse ADD COLUMN libelle TEXT",
        "ALTER TABLE mouvement_caisse ADD COLUMN categorie TEXT",
        "ALTER TABLE transfert ADD COLUMN bon TEXT",
        "ALTER TABLE transfert ADD COLUMN unite_vente_id TEXT",
        "ALTER TABLE transfert ADD COLUMN motif TEXT",
        "ALTER TABLE retour ADD COLUMN ligne_vente_id TEXT",
        // Equipe, H-2 (D34) : un prospect est un client sans vente encore.
        "ALTER TABLE client ADD COLUMN statut TEXT NOT NULL DEFAULT 'client'",
        "ALTER TABLE client ADD COLUMN origine_prospect TEXT",
        // D50 (points 10 a 16) : l'etape du prospect, le client parti.
        "ALTER TABLE client ADD COLUMN etape_prospect TEXT",
        "ALTER TABLE client ADD COLUMN raison_sortie TEXT",
        "ALTER TABLE client ADD COLUMN devenu_client_le TEXT",
        "ALTER TABLE client ADD COLUMN parti_le TEXT",
        "ALTER TABLE client ADD COLUMN revenu_le TEXT",
        // Le « Fournisseur divers » des achats sans fournisseur (25/09).
        "ALTER TABLE fournisseur ADD COLUMN est_generique INTEGER NOT NULL DEFAULT 0",
        // D35 : le nom du tiers fige a l'emission (25/10).
        "ALTER TABLE piece_commerciale ADD COLUMN tiers_nom TEXT",
        // Lot D.10 : le code du client fige a l'emission (27/10) — une
        // facture d'un passant rattache a un client garde son PAS-…
        "ALTER TABLE piece_commerciale ADD COLUMN tiers_code TEXT",
        // Le nom (et, au rattachement, le code) du client fige sur la
        // vente : le recu d'une vente sans piece le lit (01/11).
        "ALTER TABLE vente ADD COLUMN client_nom TEXT",
        "ALTER TABLE vente ADD COLUMN client_code TEXT",

        // D58 : les colonnes choisies a la saisie (01/11).
        "ALTER TABLE piece_commerciale ADD COLUMN colonnes TEXT",
        // D52 : le motif d'un jour non travaille (29/10).
        "ALTER TABLE presence ADD COLUMN motif TEXT",
    ] {
        let _ = base.executer(&adapter(sql), &[]);
    }

    // Le tiroir reste unique par defaut : c'est le comportement de la
    // boutique type, et l'imposer nominatif obligerait chaque
    // commercant a ouvrir deux caisses pour un seul comptoir.
    let _ = base.executer(
        "INSERT INTO config_app (cle, valeur) VALUES ('caisse_par_utilisateur', '0')
         ON CONFLICT (cle) DO NOTHING",
        &[],
    );
}

/// Les colonnes de roles ajoutees par la v2.
///
/// `schema.sql` decrit la table d'origine ; ces colonnes sont venues
/// avec les permissions. Sur SQLite elles arrivent par `ALTER TABLE`
/// dans les migrations — ici on les pose de la meme facon, et l'echec
/// est ignore : une colonne deja presente n'est pas une erreur.
fn colonnes_roles(base: &mut Base) {
    // Le DDL ecrit ici suit la MEME traduction de types que
    // `schema.sql`. Sans elle, ces colonnes naissaient en `int4` et
    // PostgreSQL refusait le premier `i64` qu'on leur presentait — avec
    // « error serializing parameter 3 », un message qui ne nomme pas la
    // colonne fautive et fait perdre une heure.
    let pg = base.est_postgres();
    let adapter = |sql: &str| if pg { types_postgres(sql) } else { sql.to_string() };

    for sql in [
        "ALTER TABLE role ADD COLUMN acces_total INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE role ADD COLUMN protege INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE role ADD COLUMN description TEXT",
        // v3, C-3 : les plafonds du role. Vide = pas de plafond.
        "ALTER TABLE role ADD COLUMN remise_max_pct REAL",
        "ALTER TABLE role ADD COLUMN remboursement_max INTEGER",
        "ALTER TABLE role ADD COLUMN credit_max INTEGER",
        // Equipe, G-1 : le plafond des avances d'une personne (la table
        // `employe` a pu naitre en F-2, sans lui).
        "ALTER TABLE employe ADD COLUMN avance_max INTEGER",
        "ALTER TABLE avance ADD COLUMN annule_le TEXT",
        // Revue de la paie (28/10) : les conditions figees d'une fiche
        // (point 4) et l'avance nee d'un trop-verse (point 6).
        "ALTER TABLE fiche_paie ADD COLUMN conditions TEXT",
        "ALTER TABLE avance ADD COLUMN trop_verse_fiche_id TEXT",
        // D42 : l'avance etalee (vide = tout sur la prochaine paie).
        "ALTER TABLE avance ADD COLUMN mensualite INTEGER",
        // D47 : le pret sur plusieurs mois est une avance d'une autre
        // nature (la table `pret_reglement` nait de `schema.sql`).
        "ALTER TABLE avance ADD COLUMN nature TEXT NOT NULL DEFAULT 'avance'",
        "ALTER TABLE avance ADD COLUMN retenir_des TEXT",
        "CREATE TABLE IF NOT EXISTS utilisateur_permission (
            utilisateur_id TEXT NOT NULL REFERENCES utilisateur(id),
            permission     TEXT NOT NULL,
            accorde        INTEGER NOT NULL DEFAULT 1,
            cree_le        TEXT NOT NULL,
            cree_par       TEXT,
            PRIMARY KEY (utilisateur_id, permission)
         )",
        "CREATE TABLE IF NOT EXISTS compteur_piece (
            cle     TEXT PRIMARY KEY,
            dernier INTEGER NOT NULL
         )",
    ] {
        // L'echec est ignore : une colonne deja presente n'est pas une
        // erreur, c'est le cas normal au deuxieme demarrage.
        let _ = base.executer(&adapter(sql), &[]);
    }
}

/// Rattrape l'etiquette du magasin d'usine sur les bases deja amorcees.
///
/// A l'ecran, « depot » s'appelle desormais « magasin ». Les bases
/// creees avant portent encore `Depot principal`, et un ecran qui dit
/// « magasin » partout sauf dans sa propre liste deroulante donne
/// l'impression que ce sont deux choses differentes.
///
/// La condition sur le nom EXACT est le garde-fou : un commercant qui a
/// renomme son magasin garde son nom. On ne corrige que l'etiquette
/// qu'on avait posee soi-meme.
///
/// L'entite du code, elle, s'appelle toujours `depot`. Le renommage
/// jusque dans la base touche ~200 requetes et demande une migration :
/// il est prevu, il n'est pas fait ici.
/// Reaffirme l'acces total de `patron` et `superadmin`, a CHAQUE
/// amorcage — meme sur une base deja peuplee.
///
/// `INSERT ... ON CONFLICT (nom) DO NOTHING` (plus bas) ne pose ces
/// deux roles qu'une fois : la premiere ecriture gagne pour toujours,
/// y compris si elle datait d'une version du code qui posait encore
/// `acces_total = 0`. Sans cette correction, le patron d'une base
/// amorcee tot dans le developpement de ce module resterait sans
/// permissions pour toujours — un compte qui semble exister mais ne
/// peut plus rien faire, et rien dans l'ecran ne dit pourquoi.
///
/// Pas de "reprise, une seule fois" ici (contrairement a
/// `cles_de_compteur`) : il n'y a rien a cumuler, seulement une
/// valeur a garantir. La rejouer a chaque demarrage ne coute rien et
/// ferme la porte pour de bon.
fn acces_total_toujours_reaffirme(base: &mut Base) {
    let _ = base.executer(
        "UPDATE role SET acces_total = 1 WHERE nom IN ('patron', 'superadmin')",
        &[],
    );
}

/// Les migrations de DONNEES de la v3 — sur `Base`, appelees par
/// `amorcer` (PostgreSQL) et par le serveur au demarrage d'un fichier
/// SQLite (qui ne passe pas par `amorcer`). Chacune se fait une fois ou
/// est idempotente.
pub fn migrations_de_donnees(base: &mut Base) {
    lectures_du_comptable(base);
    donner_au_role(base, "comptable", "migration_v3_comptabilite", &["comptabilite:gerer"]);
    // Equipe (F-1, PLAN-EQUIPE) : le comptable prepare la paie ; ceux
    // qui sont au comptoir suivent les clients.
    donner_au_role(base, "comptable", "migration_equipe_comptable", &["paie:preparer", "crm:suivre"]);
    donner_au_role(base, "caissier", "migration_equipe_caissier", &["crm:suivre"]);
    donner_au_role(base, "employe", "migration_equipe_employe", &["crm:suivre"]);
    // D71 : le caissier prend des cheques a la vente. Sans ce droit, la
    // vente passait et le cheque ne s'enregistrait nulle part.
    donner_au_role(base, "caissier", "migration_d71_cheques_caissier", &["cheques:gerer"]);
    if let Err(e) = crate::plan_comptable::semer_sur(base) {
        eprintln!("Plan comptable : {e}");
    }
}

/// Ajoute des permissions a un role livre d'une base installee, une
/// fois (marque `cle`) : rejouee, elle reprendrait ce que le patron a
/// retire. Un role absent (base pas encore amorcee) ne pose pas la
/// marque : la migration se fera quand il existera.
fn donner_au_role(base: &mut Base, role: &str, cle: &str, permissions: &[&str]) {
    let deja = base
        .lire_une("SELECT valeur FROM config_app WHERE cle = ?1", &parametres![cle], |r| r.get::<String>(0))
        .ok()
        .flatten()
        .is_some();
    if deja {
        return;
    }
    let actuelles = base
        .lire_une("SELECT permissions FROM role WHERE nom = ?1", &parametres![role], |r| r.get::<String>(0))
        .ok()
        .flatten();
    let Some(json) = actuelles else { return };
    let mut liste: Vec<String> = serde_json::from_str(&json).unwrap_or_default();
    for p in permissions {
        if !liste.iter().any(|x| x == p) {
            liste.push(p.to_string());
        }
    }
    let _ = base.executer(
        "UPDATE role SET permissions = ?1, modifie_le = ?2 WHERE nom = ?3",
        &parametres![serde_json::to_string(&liste).unwrap_or_else(|_| json.clone()), maintenant_iso(), role],
    );
    let _ = base.executer(
        "INSERT INTO config_app (cle, valeur) VALUES (?1, ?2) ON CONFLICT (cle) DO NOTHING",
        &parametres![cle, maintenant_iso()],
    );
}

/// v3, C-1 : le comptable d'une base DEJA installee recoit les
/// permissions de lecture que son role porte sur une base neuve
/// (`journal:lire`, `achats:lire_prix`, `rapports:lire`,
/// `tiers:lire_solde`) — sans quoi la mise a jour lui retirerait le
/// tableau de bord et les releves qu'il lisait la veille.
///
/// Appelee par `amorcer` (PostgreSQL, bases neuves) ET par le serveur
/// sur une base fichier, qui passe par `persistance::initialiser_tables`
/// et jamais par `amorcer` : sans ce second appel, le comptable d'une
/// base SQLite installee perdait son tableau de bord a la mise a jour
/// (trouve par le banc).
///
/// **Une seule fois** (marque `migration_v3_lectures` dans
/// `config_app`) : si le patron les lui retire ensuite, le prochain
/// demarrage ne les lui rend pas.
pub fn lectures_du_comptable(base: &mut Base) {
    let deja = base
        .lire_une("SELECT valeur FROM config_app WHERE cle = 'migration_v3_lectures'", &[], |r| r.get::<String>(0))
        .ok()
        .flatten()
        .is_some();
    if deja {
        return;
    }
    let actuelles = base
        .lire_une("SELECT permissions FROM role WHERE nom = 'comptable'", &[], |r| r.get::<String>(0))
        .ok()
        .flatten();
    if let Some(json) = actuelles {
        let mut liste: Vec<String> = serde_json::from_str(&json).unwrap_or_default();
        for p in ["journal:lire", "achats:lire_prix", "rapports:lire", "tiers:lire_solde"] {
            if !liste.iter().any(|x| x == p) {
                liste.push(p.to_string());
            }
        }
        let _ = base.executer(
            "UPDATE role SET permissions = ?1, modifie_le = ?2 WHERE nom = 'comptable'",
            &parametres![serde_json::to_string(&liste).unwrap_or_else(|_| json.clone()), maintenant_iso()],
        );
    }
    let _ = base.executer(
        "INSERT INTO config_app (cle, valeur) VALUES ('migration_v3_lectures', ?1)
         ON CONFLICT (cle) DO NOTHING",
        &parametres![maintenant_iso()],
    );
}

fn etiquette_magasin(base: &mut Base) {
    let _ = base.executer(
        "UPDATE depot SET nom = 'Magasin principal'
         WHERE nom = 'Dépôt principal' AND est_defaut = 1",
        &[],
    );
}

/// Pose le cloisonnement par dossier.
///
/// Idempotent comme le reste : les `ALTER` echouent en silence quand la
/// colonne existe deja, ce qui est le cas normal au deuxieme demarrage.
///
/// ## Pourquoi une valeur par defaut, et laquelle
///
/// Les bases existantes ont des lignes. Une colonne `NOT NULL` sans
/// defaut les rejetterait toutes. Le defaut les rattache donc au
/// dossier d'origine — ce qui est exactement la verite : elles ont ete
/// ecrites du temps ou il n'y en avait qu'un.
///
/// Sur PostgreSQL, le defaut n'est pas une constante mais
/// `gescom_dossier()`, qui lit le dossier de la session. **Une
/// insertion tombe donc dans le bon dossier sans que l'appelant ait a
/// le dire.** C'est ce qui evite de rouvrir les 480 `params!` du
/// projet pour y glisser un argument de plus — et chaque endroit qu'on
/// ne rouvre pas est un endroit qu'on ne casse pas.
fn cloisonnement(base: &mut Base) {
    let pg = base.est_postgres();
    let defaut = crate::dossiers::DOSSIER_DEFAUT;

    if pg {
        // `STABLE` et non `VOLATILE` : la valeur ne change pas dans une
        // requete, et PostgreSQL peut l'evaluer une seule fois.
        let _ = base.executer_lot(&format!(
            "CREATE OR REPLACE FUNCTION gescom_dossier() RETURNS text
             LANGUAGE sql STABLE AS $$
               SELECT COALESCE(
                        NULLIF(current_setting('gescom.dossier', true), ''),
                        '{defaut}')
             $$;"
        ));
    }

    let _ = base.executer(
        "CREATE TABLE IF NOT EXISTS dossier (
            id                TEXT PRIMARY KEY,
            code              TEXT NOT NULL UNIQUE,
            societe           TEXT NOT NULL,
            clos              INTEGER NOT NULL DEFAULT 0,
            cree_le           TEXT NOT NULL,
            modifie_le        TEXT NOT NULL
         )",
        &[],
    );

    // L'exercice a sa propre table (chapitre 4 du plan multi-societe) :
    // un dossier a UN stock continu mais PLUSIEURS exercices qui se
    // suivent. Une colonne sur `dossier` n'aurait pu en porter qu'un
    // seul a la fois.
    // Pas de `REFERENCES dossier(id)` : aucune autre table cloisonnee
    // n'en porte — un dossier-b utilise avant d'avoir sa ligne `dossier`
    // (un test, une migration en cours) ne doit pas etre bloque ici
    // alors qu'il ne l'est nulle part ailleurs.
    let _ = base.executer(
        "CREATE TABLE IF NOT EXISTS exercice (
            id                TEXT PRIMARY KEY,
            dossier_id        TEXT NOT NULL,
            date_debut        TEXT NOT NULL,
            date_fin          TEXT NOT NULL,
            prolonge_jusqu_au TEXT,
            clos              INTEGER NOT NULL DEFAULT 0,
            cree_le           TEXT NOT NULL,
            modifie_le        TEXT NOT NULL
         )",
        &[],
    );

    // Le dossier d'origine. Son identifiant est fixe : c'est lui que
    // portent les lignes deja ecrites.
    let annee = maintenant_iso().chars().take(4).collect::<String>();
    let now = maintenant_iso();
    let _ = base.executer(
        "INSERT INTO dossier (id, code, societe, clos, cree_le, modifie_le)
         VALUES (?1, 'PRINCIPAL', 'Ma boutique', 0, ?2, ?2)
         ON CONFLICT (id) DO NOTHING",
        &parametres![defaut, now.clone()],
    );

    // Son premier exercice, l'annee en cours. `NOT EXISTS` et non
    // `ON CONFLICT` : un dossier peut deja avoir un exercice ouvert par
    // l'ecran (pas encore le cas ici, mais le deuxieme amorcage ne doit
    // pas en recreer un identique).
    let _ = base.executer(
        "INSERT INTO exercice (id, dossier_id, date_debut, date_fin, clos, cree_le, modifie_le)
         SELECT ?1, ?2, ?3, ?4, 0, ?5, ?5
         WHERE NOT EXISTS (SELECT 1 FROM exercice WHERE dossier_id = ?2)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            defaut,
            format!("{annee}-01-01"),
            format!("{annee}-12-31"),
            now
        ],
    );

    let expression_defaut = if pg { "gescom_dossier()".to_string() } else { format!("'{defaut}'") };
    for table in crate::dossiers::TABLES_CLOISONNEES {
        let _ = base.executer(
            &format!(
                "ALTER TABLE {table} ADD COLUMN dossier_id TEXT NOT NULL \
                 DEFAULT {expression_defaut}"
            ),
            &[],
        );
        // Sans index, chaque lecture cloisonnee devient un parcours
        // complet — et le filtre qu'on vient d'imposer couterait plus
        // cher que la separation qu'il apporte.
        let _ = base.executer(
            &format!("CREATE INDEX IF NOT EXISTS idx_{table}_dossier ON {table}(dossier_id)"),
            &[],
        );
    }

    cles_de_compteur(base);
}

/// Rattache au dossier d'origine les compteurs deja en place.
///
/// **Sans cette migration, la numerotation repartirait a 1.** Les cles
/// existantes s'appellent `FAC-2026` ; le code cherche desormais
/// `<dossier>:FAC-2026`, ne le trouve pas, et refabrique FAC-2026-00001
/// — un numero deja emis. La contrainte UNIQUE bloquerait alors la
/// premiere vente du matin de la mise a jour, au comptoir, devant le
/// client.
///
/// Le `NOT LIKE '%:%'` rend la migration rejouable : une cle deja
/// prefixee ne l'est pas deux fois.
fn cles_de_compteur(base: &mut Base) {
    let _ = base.executer(
        "UPDATE compteur_piece SET cle = ?1 || cle WHERE cle NOT LIKE '%:%'",
        &parametres![format!("{}:", crate::dossiers::DOSSIER_DEFAUT)],
    );
}

/// Le stock est une CONSEQUENCE de ses mouvements, jamais ecrit en
/// direct (voir livraison-stock.md). `mouvement_stock` n'a ni UPDATE ni
/// DELETE : c'est ce qui rend un simple `AFTER INSERT` suffisant sur
/// les deux moteurs.
///
/// Ce declencheur existait deja cote SQLite, mais seulement dans
/// `persistance/v2.rs` — le chemin de la fenetre, jamais rejoue par ce
/// module. Une base amorcee UNIQUEMENT par `Base` (tous les tests, et
/// demain le serveur) n'avait donc aucun declencheur, et `stock_depot`
/// restait a zero apres chaque mouvement — une base qui semble vendre
/// mais dont le stock ne bouge jamais. Trouve en ecrivant les
/// scenarios de `creer_vente_sur_base` / `valider_facture_sur_base`.
///
/// PostgreSQL n'en avait pas non plus : `donnees_demo` ecrivait
/// `stock_depot` a la main pour compenser (voir l'historique de ce
/// fichier). Poser le meme declencheur sur les deux moteurs supprime
/// ce contournement — et le risque qu'un futur point d'ecriture
/// PostgreSQL oublie de le refaire.
fn trigger_stock(base: &mut Base) {
    if base.est_postgres() {
        let _ = base.executer_lot(
            "CREATE OR REPLACE FUNCTION gescom_stock_suit_les_mouvements()
             RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 INSERT INTO stock_depot (id, article_id, depot_id, quantite, dossier_id)
                 VALUES (md5(random()::text || clock_timestamp()::text),
                         NEW.article_id, NEW.depot_id, NEW.quantite_delta, NEW.dossier_id)
                 ON CONFLICT (article_id, depot_id)
                 DO UPDATE SET quantite = stock_depot.quantite + NEW.quantite_delta;
                 RETURN NEW;
             END;
             $$;
             DROP TRIGGER IF EXISTS stock_suit_les_mouvements ON mouvement_stock;
             CREATE TRIGGER stock_suit_les_mouvements
                 AFTER INSERT ON mouvement_stock
                 FOR EACH ROW EXECUTE FUNCTION gescom_stock_suit_les_mouvements();",
        );
    } else {
        // D-1 : le dossier du mouvement, pas la valeur par defaut.
        let _ = base.executer_lot(crate::dossiers::DECLENCHEUR_STOCK_SQLITE);
    }
    let _ = base.executer(crate::dossiers::REPARER_STOCK_DOSSIER, &[]);
}

/// Amorce une base neuve. Ne fait rien si elle ne l'est pas.
///
/// Rend `true` si l'amorcage a eu lieu.
pub fn amorcer(base: &mut Base) -> Resultat<bool> {
    // v3, D-6 : le compte limite ne touche pas au schema. Le dire, plutot
    // qu'un « permission denied for schema public » sans remede.
    if base.est_postgres() && !base.peut_migrer() {
        return Err(crate::base::Erreur(
            "Compte PostgreSQL limité : les migrations se font avec le compte propriétaire (gescom-serveur --base <adresse du propriétaire> --compte-limite NOM)."
                .to_string(),
        ));
    }
    creer_schema(base)?;
    tables_v2(base);
    colonnes_roles(base);
    acces_total_toujours_reaffirme(base);
    etiquette_magasin(base);
    cloisonnement(base);
    creer_index(base)?;
    trigger_stock(base);
    migrations_de_donnees(base);
    // v3, D-5 : une base qui existait devient un dossier a son nom, et
    // a ses dates. Une base neuve : rien a faire, la marque est posee.
    if let Err(e) = crate::dossiers::migrer_dossier_d_origine_sur(base) {
        eprintln!("Migration du dossier d'origine : {e}");
    }

    if !base_est_vide(base)? {
        return Ok(false);
    }

    let now = maintenant_iso();

    // ---- Roles ----
    for (nom, description, acces_total, protege, permissions) in roles() {
        base.executer(
            "INSERT INTO role
               (id, nom, permissions, acces_total, protege, description,
                cree_le, modifie_le, origine)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, 'amorcage')
             ON CONFLICT (nom) DO NOTHING",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                nom,
                permissions,
                acces_total as i64,
                protege as i64,
                description,
                now.clone()
            ],
        )?;
    }

    // ---- Le compte du patron ----
    // Lui seul (D43) : il change son mot de passe d'usine dans
    // l'assistant, et y cree ses vendeurs. Un deuxieme compte d'usine
    // (`employe` / `employe123`) serait un deuxieme mot de passe public ;
    // il n'existe plus que dans les donnees de demonstration.
    creer_compte_usine(base, "admin", "admin@gescom.ml", "Patron", "patron", "admin123", &now)?;

    // ---- Le minimum pour vendre ----
    // Sans depot par defaut, aucune vente ne sort de stock ; sans
    // client generique, la vente au comptoir n'a personne a qui
    // s'attacher.
    base.executer(
        "INSERT INTO depot (id, nom, est_defaut, actif, cree_le, modifie_le, origine)
         VALUES (?1, 'Magasin principal', 1, 1, ?2, ?2, 'amorcage')",
        &parametres![uuid::Uuid::new_v4().to_string(), now.clone()],
    )?;

    base.executer(
        "INSERT INTO client
           (id, code, nom, est_generique, actif, cree_le, modifie_le, origine)
         VALUES (?1, 'CLIENT00000', 'Comptant', 1, 1, ?2, ?2, 'amorcage')",
        &parametres![uuid::Uuid::new_v4().to_string(), now.clone()],
    )?;

    base.executer(
        "INSERT INTO parametres_societe (id, nom, devise, modifie_le)
         VALUES (1, 'Ma boutique', 'FCFA', ?1)
         ON CONFLICT (id) DO NOTHING",
        &parametres![now],
    )?;

    // Les roles existent maintenant : les migrations qui leur ajoutent
    // des droits (et qui attendaient qu'ils existent) passent.
    migrations_de_donnees(base);

    // D43 : une base neuve attend son assistant. Les donnees de
    // demonstration retirent la marque (`donnees_demo`).
    crate::assistant::marquer_a_faire(base);

    Ok(true)
}

/// Un compte d'usine, oblige de changer son mot de passe.
fn creer_compte_usine(
    base: &mut Base,
    pseudo: &str,
    email: &str,
    nom_affiche: &str,
    role: &str,
    mdp: &str,
    now: &str,
) -> Resultat<()> {
    let deja: Option<String> = base.lire_une(
        "SELECT utilisateur_id FROM utilisateur_auth WHERE pseudo = ?1",
        &parametres![pseudo],
        |r| r.get::<String>(0),
    )?;
    if deja.is_some() {
        return Ok(());
    }
    let role_id: String = base
        .lire_une("SELECT id FROM role WHERE nom = ?1", &parametres![role], |r| r.get::<String>(0))?
        .ok_or_else(|| crate::base::Erreur(format!("Rôle « {role} » absent")))?;
    let utilisateur_id = uuid::Uuid::new_v4().to_string();
    base.executer(
        "INSERT INTO utilisateur
           (id, nom, role_id, actif, cree_le, modifie_le, origine)
         VALUES (?1, ?2, ?3, 1, ?4, ?4, 'amorcage')",
        &parametres![utilisateur_id.clone(), nom_affiche, role_id, now],
    )?;
    let hash = crate::auth::hasher_mot_de_passe_pub(mdp).map_err(crate::base::Erreur)?;
    base.executer(
        "INSERT INTO utilisateur_auth
           (utilisateur_id, pseudo, email, mot_de_passe, doit_changer_mdp)
         VALUES (?1, ?2, ?3, ?4, 1)",
        &parametres![utilisateur_id, pseudo, email, hash],
    )?;
    Ok(())
}

/// Une base d'essai (D43) : pas d'assistant — une base de
/// demonstration n'est pas une boutique — et le compte de l'employe que
/// les scenarios et le banc utilisent (`employe` / `employe123`).
/// Appele par `donnees_demo`, et par le serveur sous `GESCOM_DEMO=1`.
pub fn mode_essai(base: &mut Base) -> Resultat<()> {
    creer_compte_usine(base, "employe", "employe@gescom.ml", "Employé", "employe", "employe123", &maintenant_iso())?;
    crate::assistant::marquer_fait(base);
    Ok(())
}

/// Les comptes crees, pour que le serveur les annonce au demarrage.
/// D43 : le patron seul ; `employe` vient avec les donnees de demo.
pub const COMPTES_USINE: &[(&str, &str, &str)] = &[("admin", "admin123", "patron")];

// =====================================================================
//  LES DONNEES DE DEMONSTRATION
// =====================================================================

/// Un catalogue de quoi essayer : articles, unites, stock, clients.
///
/// Créées UNIQUEMENT si `GESCOM_DEMO=1`, meme regle que cote SQLite.
/// Chez un commercant, ces articles seraient a supprimer un par un —
/// on ne les cree donc jamais sans le demander.
///
/// Elles servent aussi a autre chose : elles font passer la facade sur
/// bien plus de tables que l'amorcage minimal, et c'est ainsi qu'on
/// trouve les ecarts de dialecte avant un commercant.
pub fn donnees_demo(base: &mut Base) -> Resultat<(usize, usize)> {
    let now = maintenant_iso();

    mode_essai(base)?;

    // ---- Clients ----
    let clients = [
        ("CLIENT00001", "Amadou Diarra", Some("76000001")),
        ("CLIENT00002", "Fatoumata Koné", Some("65000002")),
        ("CLIENT00003", "Ibrahim Traoré", Some("70000003")),
        ("CLIENT00004", "Mariam Coulibaly", None),
    ];
    for (code, nom, tel) in clients {
        base.executer(
            "INSERT INTO client
               (id, code, nom, telephone, est_generique, actif,
                cree_le, modifie_le, origine)
             VALUES (?1, ?2, ?3, ?4, 0, 1, ?5, ?5, 'demo')
             ON CONFLICT (code) DO NOTHING",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                code,
                nom,
                tel.map(|t| t.to_string()),
                now.clone()
            ],
        )?;
    }

    // ---- Categories ----
    let mut categories = Vec::new();
    for nom in ["Alimentation", "Hygiène", "Boissons"] {
        let id = uuid::Uuid::new_v4().to_string();
        base.executer(
            "INSERT INTO categorie
               (id, nom, schema_attributs, actif, cree_le, modifie_le, origine)
             VALUES (?1, ?2, '[]', 1, ?3, ?3, 'demo')",
            &parametres![id.clone(), nom, now.clone()],
        )?;
        categories.push(id);
    }

    // ---- Le depot ou poser le stock ----
    let depot: String = base
        .lire_une(
            "SELECT id FROM depot WHERE est_defaut = 1 LIMIT 1",
            &[],
            |r| r.get::<String>(0),
        )?
        .ok_or_else(|| crate::base::Erreur("Aucun magasin par défaut".into()))?;

    // ---- Articles, unites, stock ----
    // (nom, categorie, unite de base, [(libelle, facteur, prix)], stock)
    let articles: Vec<(&str, usize, &str, Vec<(&str, f64, i64)>, f64)> = vec![
        ("Sucre", 0, "kg", vec![("kg", 1.0, 800), ("sac 50kg", 50.0, 35000)], 200.0),
        ("Riz local", 0, "kg", vec![("kg", 1.0, 600), ("sac 25kg", 25.0, 13500)], 150.0),
        ("Huile végétale", 0, "litre", vec![("litre", 1.0, 1200), ("bidon 20L", 20.0, 22000)], 80.0),
        ("Lait en poudre", 0, "boîte", vec![("boîte", 1.0, 2500)], 40.0),
        ("Savon de Marseille", 1, "pièce", vec![("pièce", 1.0, 350), ("carton 48", 48.0, 15000)], 300.0),
        ("Eau de javel", 1, "litre", vec![("litre", 1.0, 500)], 60.0),
        ("Coca-Cola 33cl", 2, "unité", vec![("bouteille", 1.0, 600), ("casier 24", 24.0, 12000)], 48.0),
        ("Eau minérale 1,5L", 2, "unité", vec![("bouteille", 1.0, 400), ("pack 6", 6.0, 2200)], 120.0),
    ];

    let mut nb_articles = 0;
    for (nom, cat, unite_base, unites, stock) in &articles {
        let article_id = uuid::Uuid::new_v4().to_string();
        base.executer(
            "INSERT INTO article
               (id, nom, categorie_id, unite_base, gere_en_stock, attributs,
                actif, cree_le, modifie_le, origine)
             VALUES (?1, ?2, ?3, ?4, 1, '{}', 1, ?5, ?5, 'demo')",
            &parametres![
                article_id.clone(),
                *nom,
                categories[*cat].clone(),
                *unite_base,
                now.clone()
            ],
        )?;
        nb_articles += 1;

        for (libelle, facteur, prix) in unites {
            base.executer(
                "INSERT INTO unite_vente
                   (id, article_id, libelle, facteur, prix_reference, actif,
                    cree_le, modifie_le, origine)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?6, 'demo')",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    article_id.clone(),
                    *libelle,
                    *facteur,
                    *prix,
                    now.clone()
                ],
            )?;
        }

        // Le stock passe par un MOUVEMENT, jamais par le compteur : il
        // est un cache tenu par un declencheur, et l'ecrire en direct
        // ferait diverger le stock de son historique (voir
        // livraison-stock.md).
        base.executer(
            "INSERT INTO mouvement_stock
               (id, article_id, depot_id, type_mouvement, quantite_delta,
                motif, auteur_id, date_mouvement, cree_le, cree_par, origine)
             VALUES (?1, ?2, ?3, 'entree', ?4, 'Stock initial (démo)',
                     'demo', ?5, ?5, 'demo', 'demo')",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                article_id.clone(),
                depot.clone(),
                *stock,
                now.clone()
            ],
        )?;

        // `stock_suit_les_mouvements` (pose par `trigger_stock`, sur les
        // deux moteurs) met `stock_depot` a jour tout seul : plus besoin
        // de l'ecrire ici a la main, ni de distinguer les moteurs.
    }

    Ok((nb_articles, clients.len()))
}

// =====================================================================
//  LE COMPTE POSTGRESQL LIMITE (v3, D-6 — D10)
// =====================================================================
//
// Le logiciel se connectait avec `postgres`, le compte tout-puissant :
// pour lui, PostgreSQL ne refuse rien. La separation des dossiers
// reposait donc sur le code seul — le detecteur arrete un filtre oublie
// pendant les tests, mais si le test manque, deux commerces se melangent
// en silence (PLAN-MULTISOCIETE, decision 7).
//
// Le compte limite lit et ecrit les donnees, et rien d'autre : ni
// schema, ni roles, ni contournement du cloisonnement. Sur chaque table
// cloisonnee, une politique de ligne (RLS) ne lui montre et ne le laisse
// ecrire QUE le dossier de sa session (`gescom_dossier()`). Le
// proprietaire garde la main (il n'est pas soumis aux politiques) : c'est
// lui qui migre, avec `gescom-serveur --compte-limite NOM`, a chaque mise
// a jour. Le mot de passe ne s'ecrit nulle part dans le depot (D10).

/// Un nom de role PostgreSQL sans guillemets : lettres, chiffres, `_`.
pub fn nom_de_compte_valide(nom: &str) -> Result<String, String> {
    let n = nom.trim();
    let ok = !n.is_empty()
        && n.len() <= 63
        && n.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !ok || n == "postgres" || n.starts_with("pg_") {
        return Err(format!(
            "Nom de compte refusé : « {n} ». Minuscules, chiffres et _ ; ni postgres ni pg_…"
        ));
    }
    Ok(n.to_string())
}

/// Les instructions qui cloisonnent une table pour le compte limite.
/// `exercice` se LIT dans tous les dossiers (des dates, rien de secret :
/// la liste des dossiers compte leurs exercices ouverts) et ne s'ecrit
/// que dans le sien. Pure.
pub fn politiques_de(table: &str) -> Vec<String> {
    let mut v = vec![
        format!("ALTER TABLE {table} ENABLE ROW LEVEL SECURITY"),
        format!("DROP POLICY IF EXISTS gescom_cloison ON {table}"),
        format!(
            "CREATE POLICY gescom_cloison ON {table} \
             USING (dossier_id = gescom_dossier()) WITH CHECK (dossier_id = gescom_dossier())"
        ),
        format!("DROP POLICY IF EXISTS gescom_lecture ON {table}"),
    ];
    if table == "exercice" {
        v.push(format!("CREATE POLICY gescom_lecture ON {table} FOR SELECT USING (true)"));
    }
    v
}

/// Cree (ou remet d'aplomb) le compte limite, ses droits, et le
/// cloisonnement par le moteur. A lancer avec le compte PROPRIETAIRE,
/// apres `amorcer`. Rejouable : a chaque mise a jour, il couvre les
/// tables nees depuis.
pub fn poser_compte_limite(base: &mut Base, nom: &str, mot_de_passe: &str) -> Result<(), String> {
    if !base.est_postgres() {
        return Err("Le compte limité est propre à PostgreSQL : sur SQLite, il n'y a pas de comptes.".to_string());
    }
    let nom = nom_de_compte_valide(nom)?;
    if mot_de_passe.chars().count() < 12 {
        return Err("Mot de passe du compte limité : 12 caractères au moins.".to_string());
    }
    let existe = base
        .lire_une("SELECT rolname::text FROM pg_roles WHERE rolname = ?1", &parametres![nom.clone()], |r| r.get::<String>(0))
        .map_err(|e| e.0)?
        .is_some();
    // Le mot de passe ne se concatene pas : PostgreSQL le cite lui-meme
    // (`format(%L)`), et l'instruction obtenue s'execute ensuite.
    let verbe = if existe { "ALTER" } else { "CREATE" };
    let instruction: String = base
        .lire_une(
            &format!(
                "SELECT format('{verbe} ROLE %I LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOBYPASSRLS \
                 NOREPLICATION PASSWORD %L', ?1::text, ?2::text)"
            ),
            &parametres![nom.clone(), mot_de_passe],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .ok_or("format() n'a rien rendu")?;
    base.executer_lot(&instruction).map_err(|e| e.0)?;

    let base_courante: String = base
        .lire_une("SELECT format('%I', current_database())", &[], |r| r.get::<String>(0))
        .map_err(|e| e.0)?
        .unwrap_or_default();
    let mut lot = vec![
        format!("REVOKE CREATE ON SCHEMA public FROM {nom}"),
        format!("GRANT CONNECT ON DATABASE {base_courante} TO {nom}"),
        format!("GRANT USAGE ON SCHEMA public TO {nom}"),
        format!("GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {nom}"),
        format!("GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO {nom}"),
        format!("GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO {nom}"),
        format!("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {nom}"),
        format!("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO {nom}"),
    ];
    for table in crate::dossiers::TABLES_CLOISONNEES {
        lot.extend(politiques_de(table));
    }
    base.executer_lot(&(lot.join(";\n") + ";")).map_err(|e| e.0)
}

#[cfg(test)]
mod tests_compte_limite {
    use super::*;

    #[test]
    fn un_nom_de_compte_se_juge() {
        assert_eq!(nom_de_compte_valide(" gescom_app ").unwrap(), "gescom_app");
        for mauvais in ["", "Gescom", "1app", "app;drop", "postgres", "pg_x", "a b", "é"] {
            assert!(nom_de_compte_valide(mauvais).is_err(), "{mauvais}");
        }
    }

    #[test]
    fn chaque_table_cloisonnee_a_sa_politique_et_exercice_se_lit_partout() {
        let p = politiques_de("vente");
        assert!(p.iter().any(|l| l.contains("ENABLE ROW LEVEL SECURITY")));
        assert!(p.iter().any(|l| l.contains("WITH CHECK (dossier_id = gescom_dossier())")));
        assert!(!p.iter().any(|l| l.contains("USING (true)")));
        assert!(politiques_de("exercice").iter().any(|l| l.contains("FOR SELECT USING (true)")));
    }
}

#[cfg(test)]
mod tests_colonnes {
    /// Les couples (table, colonne) des `ALTER TABLE t ADD COLUMN c` d'un source.
    fn colonnes(source: &str) -> std::collections::BTreeSet<(String, String)> {
        let mut v = std::collections::BTreeSet::new();
        for morceau in source.split("ALTER TABLE ").skip(1) {
            let mots: Vec<&str> = morceau.split_whitespace().take(4).collect();
            if mots.len() == 4 && mots[1] == "ADD" && mots[2] == "COLUMN" {
                let nettoie = |s: &str| s.trim_matches(|c: char| !c.is_alphanumeric() && c != '_').to_string();
                v.insert((nettoie(mots[0]), nettoie(mots[3])));
            }
        }
        v
    }

    /// Une colonne que la fenetre (SQLite, persistance/) ajoute a une
    /// base existante doit aussi etre rejouee par l'amorcage, qui est le
    /// chemin du serveur et de PostgreSQL. Sinon une base amorcee avant
    /// que la colonne entre dans schema.sql ne la recoit jamais.
    #[test]
    fn chaque_colonne_de_la_fenetre_est_rejouee_ici() {
        let ici = colonnes(include_str!("amorcage.rs"));
        for (nom, source) in [("persistance/mod.rs", include_str!("persistance/mod.rs")), ("persistance/v2.rs", include_str!("persistance/v2.rs"))] {
            let manque: Vec<_> = colonnes(source)
                .into_iter()
                .filter(|(t, c)| t != "{table}" && !ici.contains(&(t.clone(), c.clone())))
                .collect();
            assert!(manque.is_empty(), "{nom} ajoute des colonnes que l'amorcage ne rejoue pas : {manque:?}");
        }
    }

    /// Et l'inverse : une base SQLite installee ne passe PAS par
    /// l'amorcage. Une colonne posee ici seulement lui manque pour
    /// toujours (F1 : `avance.nature`, les avances cassees a la mise a
    /// jour).
    #[test]
    fn chaque_colonne_d_ici_est_ajoutee_aux_bases_sqlite_installees() {
        let mut fichier = colonnes(include_str!("persistance/mod.rs"));
        fichier.extend(colonnes(include_str!("persistance/v2.rs")));
        let manque: Vec<_> = colonnes(include_str!("amorcage.rs"))
            .into_iter()
            .filter(|(t, c)| t != "{table}" && !t.is_empty() && t != "t" && !fichier.contains(&(t.clone(), c.clone())))
            .collect();
        assert!(manque.is_empty(), "persistance/ n'ajoute pas ces colonnes aux bases installees : {manque:?}");
    }
}
