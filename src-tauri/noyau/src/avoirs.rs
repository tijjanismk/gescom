//! Commandes Tauri pour les avoirs à la vente et le scanner de code-barres.

use crate::utils::maintenant_iso;

// =====================================================================
//  AVOIRS CLIENT
// =====================================================================

/// Lire les avoirs ouverts d'un client spécifique.
pub fn lire_avoirs_client(
    conn: &rusqlite::Connection,
    client_id: String,
) -> Result<Vec<serde_json::Value>, String> {

    let mut stmt = conn.prepare(
        "SELECT id, montant, cree_le
         FROM avoir
         WHERE client_id = ?1 AND statut = 'ouvert'
         ORDER BY cree_le ASC"
    ).map_err(|e| e.to_string())?;

    let x = stmt.query_map(rusqlite::params![client_id], |row| {
        Ok(serde_json::json!({
            "id":      row.get::<_, String>(0)?,
            "montant": row.get::<_, i64>(1)?,
            "cree_le": row.get::<_, String>(2)?,
        }))
    })
    .map_err(|e| e.to_string())?
    .filter_map(|r| r.ok())
    .collect();

    Ok(x)
}

/// Total des avoirs ouverts d'un client.
pub fn total_avoirs_client(
    conn: &rusqlite::Connection,
    client_id: String,
) -> Result<i64, String> {

    let total: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
         FROM avoir WHERE client_id = ?1 AND statut = 'ouvert'",
        rusqlite::params![client_id],
        |r| r.get(0),
    ).unwrap_or(0);

    Ok(total)
}

/// Appliquer un avoir à une vente.
/// Consomme les avoirs du plus ancien au plus récent.
/// Retourne le montant d'avoir effectivement appliqué.
pub fn appliquer_avoir_vente(
    conn: &mut rusqlite::Connection,
    vente_id: String,
    client_id: String,
    montant_demande: i64,
) -> Result<i64, String> {
    let maintenant = maintenant_iso();
    let auteur_id = crate::argent::id_utilisateur_courant_pub(&conn);

    // D40 — pot commun `client0000` : sans cette garde, le premier
    // passant venu consommait le credit d'un autre. Troisieme et
    // dernier chemin de consommation d'avoirs.
    if crate::utils::est_client_generique(&conn, &client_id) {
        return Err("Pas d'avoir pour un client comptant.".to_string());
    }

    // Transaction : consommation d'avoirs, paiement et statut forment un
    // tout. Une coupure au milieu laissait un avoir consomme sans
    // paiement en face — le client perdait son credit.
    let conn = conn.transaction().map_err(|e| e.to_string())?;

    // La vente se LIT avant de consommer (A1) : elle est de ce client, et
    // l'avoir n'en paie que ce qu'elle doit.
    let (statut_vente, total_vente, deja_paye): (String, i64, i64) = conn.query_row(
        "SELECT v.statut,
                CAST(COALESCE((SELECT SUM(prix_pratique * quantite) FROM ligne_vente WHERE vente_id = v.id), 0) AS INTEGER),
                CAST(COALESCE((SELECT SUM(montant) FROM paiement WHERE vente_id = v.id), 0) AS INTEGER)
         FROM vente v WHERE v.id = ?1 AND v.client_id = ?2",
        rusqlite::params![vente_id, client_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).map_err(|_| "Cette vente n'est pas de ce client.".to_string())?;
    let montant_demande =
        crate::coeur::annulations::avoir_applicable(&statut_vente, total_vente, deja_paye, montant_demande)?;

    // Lire les avoirs ouverts du client (du plus ancien au plus récent)
    let avoirs: Vec<(String, i64, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT id, montant, piece_id FROM avoir
             WHERE client_id = ?1 AND statut = 'ouvert'
             ORDER BY cree_le ASC"
        ).map_err(|e| e.to_string())?;

        let x = stmt.query_map(rusqlite::params![client_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?,
                row.get::<_, Option<String>>(2)?))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
        x
    };

    let mut reste_a_consommer = montant_demande;
    let mut total_applique: i64 = 0;

    for (avoir_id, montant_avoir, piece_avoir) in avoirs {
        if reste_a_consommer <= 0 { break; }

        if montant_avoir <= reste_a_consommer {
            // Consommer l'avoir entièrement
            conn.execute(
                // 'consomme' — meme valeur que creer_vente. 'utilise'
                // etait un troisieme vocabulaire pour le meme etat.
                "UPDATE avoir SET statut = 'consomme', vente_utilisation_id = ?1
                 WHERE id = ?2",
                rusqlite::params![vente_id, avoir_id],
            ).map_err(|e| e.to_string())?;

            total_applique += montant_avoir;
            reste_a_consommer -= montant_avoir;
        } else {
            // Consommer partiellement — diviser l'avoir en deux
            let montant_utilise = reste_a_consommer;
            let montant_restant = montant_avoir - montant_utilise;

            // Marquer l'avoir original comme utilisé
            conn.execute(
                // 'consomme' — meme valeur que creer_vente. 'utilise'
                // etait un troisieme vocabulaire pour le meme etat.
                "UPDATE avoir SET statut = 'consomme', vente_utilisation_id = ?1
                 WHERE id = ?2",
                rusqlite::params![vente_id, avoir_id],
            ).map_err(|e| e.to_string())?;

            // Le solde HERITE du piece_id : l'AVC d'origine continue
            // d'afficher le credit qui lui reste, au lieu de tomber a
            // zero des la premiere consommation partielle (bug #8).
            conn.execute(
                "INSERT INTO avoir
                 (id, client_id, piece_id, montant, statut, cree_le, origine)
                 VALUES (?1, ?2, ?3, ?4, 'ouvert', ?5, 'avoir_solde')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    client_id, piece_avoir, montant_restant, maintenant
                ],
            ).map_err(|e| e.to_string())?;

            total_applique += montant_utilise;
            reste_a_consommer = 0;
        }
    }

    if total_applique > 0 {
        // Enregistrer le paiement par avoir
        conn.execute(
            "INSERT INTO paiement
             (id, vente_id, montant, mode, date_paiement, auteur_id, cree_le, cree_par, origine)
             VALUES (?1, ?2, ?3, 'avoir', ?4, ?5, ?6, ?7, 'app')",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                vente_id, total_applique,
                maintenant, auteur_id, maintenant, auteur_id
            ],
        ).map_err(|e| e.to_string())?;

        // Mettre à jour le statut de la vente
        let total_vente: i64 = conn.query_row(
            "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS INTEGER)
             FROM ligne_vente WHERE vente_id = ?1",
            rusqlite::params![vente_id], |r| r.get(0),
        ).unwrap_or(0);

        let total_paye: i64 = conn.query_row(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
             FROM paiement WHERE vente_id = ?1",
            rusqlite::params![vente_id], |r| r.get(0),
        ).unwrap_or(0);

        // Meme regle que creer_vente, via le coeur teste.
        let statut = match crate::coeur::calcul::statut_vente(total_vente, total_paye) {
            crate::coeur::calcul::StatutVente::Payee => "payee",
            crate::coeur::calcul::StatutVente::PartiellementPayee => "partiellement_payee",
            crate::coeur::calcul::StatutVente::CreanceOuverte => "creance_ouverte",
        };

        conn.execute(
            "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3",
            rusqlite::params![statut, maintenant, vente_id],
        ).map_err(|e| e.to_string())?;
        // D41 : un avoir qui laisse 5 F au plus solde la vente, ici.
        crate::creances::solder_residu(&conn, &vente_id, &auteur_id, &maintenant)?;

        // Journal
        conn.execute(
            "INSERT INTO journal
             (id, type_evenement, entite_type, entite_id, auteur_id,
              nouveau_valeur, origine, date_evenement)
             VALUES (?1, 'avoir_applique', 'vente', ?2, ?3, ?4, 'app', ?5)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                vente_id, auteur_id,
                format!(r#"{{"montant_avoir":{}}}"#, total_applique),
                maintenant
            ],
        ).ok();
    }

    conn.commit().map_err(|e| e.to_string())?;
    Ok(total_applique)
}

// =====================================================================
//  SCANNER CODE-BARRES
// =====================================================================

/// Chercher un article par son code-barres.
pub fn chercher_article_par_code_barre(
    conn: &rusqlite::Connection,
    code_barre: String,
) -> Result<Option<serde_json::Value>, String> {

    // Repli sur n'importe quel depot actif : sans depot par defaut, le
    // scan echouait au lieu de simplement afficher un stock approximatif.
    let depot_id: String = conn.query_row(
        "SELECT id FROM depot WHERE est_defaut = 1 AND actif = 1 LIMIT 1",
        [], |r| r.get(0),
    ).or_else(|_| conn.query_row(
        "SELECT id FROM depot WHERE actif = 1 ORDER BY nom LIMIT 1",
        [], |r| r.get(0),
    )).map_err(|_| "Aucun magasin actif".to_string())?;

    // L'article d'abord, ses unites ensuite. Un `JOIN unite_vente` avec
    // `LIMIT 1` ne renvoyait QU'UNE unite — la plus petite : le carton
    // disparaissait du POS et l'article partait au detail sans que
    // personne ne le remarque.
    // Le code peut designer l'ARTICLE (unite de base) ou une UNITE
    // precise — le carton porte son propre EAN (D45). On renvoie
    // `unite_scannee_id` pour que le POS preselectionne le bon
    // conditionnement : sans ca, scanner un carton le vendrait au
    // detail, au prix de la piece.
    let base = conn.query_row(
        "SELECT a.id, a.nom, a.unite_base, COALESCE(sd.quantite, 0),
                (SELECT uv.id FROM unite_vente uv
                 WHERE uv.code_barre = ?1 AND uv.actif = 1 LIMIT 1)
         FROM article a
         LEFT JOIN stock_depot sd ON sd.article_id = a.id AND sd.depot_id = ?2
         WHERE (a.code_barre = ?1
                OR a.id = (SELECT uv.article_id FROM unite_vente uv
                           WHERE uv.code_barre = ?1 AND uv.actif = 1 LIMIT 1))
           AND a.actif = 1
         LIMIT 1",
        rusqlite::params![code_barre, depot_id],
        |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, String>(1)?,
            r.get::<_, String>(2)?, r.get::<_, f64>(3)?,
            r.get::<_, Option<String>>(4)?,
        )),
    );

    let (art_id, art_nom, unite_base, stock, unite_scannee) = match base {
        Ok(v) => v,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };

    let unites: Vec<serde_json::Value> = {
        let mut st = conn.prepare(
            "SELECT id, libelle, facteur, prix_reference
             FROM unite_vente
             WHERE article_id = ?1 AND actif = 1
             ORDER BY facteur ASC"
        ).map_err(|e| e.to_string())?;

        let v = st.query_map(rusqlite::params![art_id], |r| {
            Ok(serde_json::json!({
                "id":             r.get::<_, String>(0)?,
                "libelle":        r.get::<_, String>(1)?,
                "facteur":        r.get::<_, f64>(2)?,
                "prix_reference": r.get::<_, i64>(3)?,
            }))
        }).map_err(|e| e.to_string())?
          .filter_map(|r| r.ok())
          .collect();
        v
    };

    if unites.is_empty() {
        return Err(format!("L'article « {} » n'a aucune unité de vente.", art_nom));
    }

    // Le cas « code inconnu » est deja traite plus haut par un retour
    // anticipe : plus de match a faire ici.
    Ok(Some(serde_json::json!({
        "id":         art_id,
        "nom":        art_nom,
        "unite_base": unite_base,
        "stock":      stock,
        "unites":     unites,
        // null = le code designait l'article, pas un conditionnement.
        "unite_scannee_id": unite_scannee,
    })))
}

/// Lire ou sauvegarder la config du scanner.
pub fn lire_config_scanner(
    conn: &rusqlite::Connection,
) -> Result<bool, String> {

    crate::comptoir::lire_config_scanner(&conn)
}

pub fn sauvegarder_config_scanner(
    conn: &rusqlite::Connection,
    actif: bool,
) -> Result<(), String> {

    conn.execute(
        "INSERT INTO config_app (cle, valeur) VALUES ('scanner_actif', ?1)
         ON CONFLICT(cle) DO UPDATE SET valeur = ?1",
        rusqlite::params![if actif { "1" } else { "0" }],
    ).map_err(|e| e.to_string())?;

    Ok(())
}

/// Enregistrer le code-barres d'un article depuis les paramètres.
pub fn sauvegarder_code_barre_article(
    conn: &rusqlite::Connection,
    article_id: String,
    code_barre: String,
) -> Result<(), String> {
    let maintenant = maintenant_iso();

    conn.execute(
        "UPDATE article SET code_barre = ?1, modifie_le = ?2 WHERE id = ?3",
        rusqlite::params![code_barre, maintenant, article_id],
    ).map_err(|e| e.to_string())?;

    Ok(())
}

/// Lire tous les articles avec leurs codes-barres pour la page Paramètres.
pub fn lire_articles_avec_codes_barres(
    conn: &rusqlite::Connection,
) -> Result<Vec<serde_json::Value>, String> {

    let mut stmt = conn.prepare(
        "SELECT id, nom, unite_base, code_barre
         FROM article WHERE actif = 1 ORDER BY nom ASC"
    ).map_err(|e| e.to_string())?;

    let x = stmt.query_map([], |row| {
        Ok(serde_json::json!({
            "id":         row.get::<_, String>(0)?,
            "nom":        row.get::<_, String>(1)?,
            "unite_base": row.get::<_, String>(2)?,
            "code_barre": row.get::<_, Option<String>>(3)?,
        }))
    })
    .map_err(|e| e.to_string())?
    .filter_map(|r| r.ok())
    .collect();
    Ok(x)
}

// =====================================================================
//  CONVERSION D'UN AVOIR EN REMBOURSEMENT
// =====================================================================

/// Rembourse en espèces un avoir client encore ouvert.
///
/// Le client renonce à son crédit et repart avec l'argent. C'est un
/// DÉCAISSEMENT : le garde-fou serveur est obligatoire, sur le modèle
/// de `regler_creance` et de `regler_dette_fournisseur` (bug #3) — le
/// front peut afficher un montant périmé, ou la commande être appelée
/// directement.
///
/// Le crédit restant est recalculé ici, jamais reçu du client. On
/// consomme du plus ancien au plus récent (D5), et un avoir entamé est
/// scindé pour que le solde reste disponible.
pub fn rembourser_avoir(
    conn: &mut rusqlite::Connection,
    // Pièce AVC visée. Le crédit se lit par `avoir.piece_id` (D44).
    piece_id: String,
    montant: i64,
    mode: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    if montant <= 0 {
        return Err("Le montant doit être positif".to_string());
    }
    let maintenant = maintenant_iso();
    let role = utilisateur_role.as_deref().unwrap_or("patron");
    let auteur_id = crate::argent::id_utilisateur_par_role(&conn, role);

    // Une sortie de caisse sans session ouverte est invisible au
    // rapprochement du soir : on refuse AVANT d'ecrire quoi que ce
    // soit, plutot que de laisser filer l'argent hors du tiroir.
    // Meme helper que partout ailleurs : le front detecte le code
    // CAISSE_FERMEE et propose d'ouvrir la caisse sans quitter l'ecran.
    let session_id = crate::utils::exiger_session_caisse(&conn)?;

    let avoirs: Vec<(String, String, i64)> = {
        let mut st = conn.prepare(
            "SELECT a.id, a.client_id, a.montant FROM avoir a
             WHERE a.piece_id = ?1 AND a.statut = 'ouvert'
             ORDER BY a.cree_le ASC"
        ).map_err(|e| e.to_string())?;
        let v = st.query_map(rusqlite::params![piece_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        }).map_err(|e| e.to_string())?
          .filter_map(|r| r.ok())
          .collect();
        v
    };

    let credit: i64 = avoirs.iter().map(|(_, _, m)| m).sum();
    if credit <= 0 {
        return Err("Cet avoir est déjà entièrement consommé ou remboursé.".to_string());
    }

    // Plafonne au credit reel : le front peut afficher un montant
    // perime si un autre poste a consomme l'avoir entre-temps.
    let a_rembourser = montant.min(credit);

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut reste = a_rembourser;
    let mut client_id = String::new();

    for (avoir_id, cli, montant_avoir) in &avoirs {
        if reste <= 0 { break; }
        client_id = cli.clone();

        if *montant_avoir <= reste {
            tx.execute(
                // 'rembourse' et non 'consomme' : le credit n'a pas ete
                // depense en marchandise, il est sorti de la caisse.
                // Confondre les deux fausserait toute analyse ulterieure.
                "UPDATE avoir SET statut = 'rembourse' WHERE id = ?1",
                rusqlite::params![avoir_id],
            ).map_err(|e| e.to_string())?;
            reste -= montant_avoir;
        } else {
            tx.execute(
                "UPDATE avoir SET statut = 'rembourse', montant = ?1 WHERE id = ?2",
                rusqlite::params![reste, avoir_id],
            ).map_err(|e| e.to_string())?;
            // Le solde reste disponible, rattache a la meme AVC (D44).
            tx.execute(
                "INSERT INTO avoir
                 (id, client_id, piece_id, montant, statut, cree_le, origine)
                 VALUES (?1, ?2, ?3, ?4, 'ouvert', ?5, 'avoir_solde')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), cli, piece_id,
                    montant_avoir - reste, maintenant
                ],
            ).map_err(|e| e.to_string())?;
            reste = 0;
        }
    }

    tx.execute(
        "INSERT INTO mouvement_caisse
         (id, session_id, sens, moyen, montant, motif,
          operation_id, date_mouvement, cree_le, cree_par, origine)
         VALUES (?1,?2,'sortie',?3,?4,'remboursement',?5,?6,?7,?8,'app')",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(), session_id, mode,
            a_rembourser, piece_id, maintenant, maintenant, auteur_id
        ],
    ).map_err(|e| e.to_string())?;

    // L'AVC passe a 'paye' quand plus rien n'est ouvert dessus : c'est
    // ce que `lire_toutes_pieces_client` affiche en « reste ».
    let credit_restant: i64 = tx.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER) FROM avoir
         WHERE piece_id = ?1 AND statut = 'ouvert'",
        rusqlite::params![piece_id], |r| r.get(0),
    ).unwrap_or(0);

    if credit_restant <= 0 {
        tx.execute(
            "UPDATE piece_commerciale SET statut = 'paye', modifie_le = ?1
             WHERE id = ?2",
            rusqlite::params![maintenant, piece_id],
        ).ok();
    }

    tx.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'avoir_rembourse','piece',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(), piece_id, auteur_id,
            format!(r#"{{"montant":{},"mode":"{}","client":"{}"}}"#,
                    a_rembourser, mode, client_id),
            maintenant
        ],
    ).ok();

    tx.commit().map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "montant_rembourse": a_rembourser,
        "credit_restant":    credit_restant,
        "solde":             credit_restant <= 0,
    }))
}

// =====================================================================
//  SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================
//
// `avoir`, `paiement`, `vente`, `mouvement_caisse`, `journal`, `depot`,
// `stock_depot` sont cloisonnes ; `article`, `unite_vente`, `config_app`
// ne le sont pas.

use crate::base::Base;
use crate::parametres;

pub fn lire_avoirs_client_sur_base(base: &mut Base, client_id: String) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT id, montant, cree_le FROM avoir
         WHERE client_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2
         ORDER BY cree_le ASC",
        &parametres![client_id, dossier],
        |r| {
            Ok(serde_json::json!({
                "id":      r.get::<String>(0)?,
                "montant": r.get::<i64>(1)?,
                "cree_le": r.get::<String>(2)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

pub fn total_avoirs_client_sur_base(base: &mut Base, client_id: String) -> Result<i64, String> {
    let dossier = base.dossier().to_string();
    Ok(base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM avoir WHERE client_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2",
            &parametres![client_id, dossier],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0))
}

fn statut_vente_apres(tx: &mut crate::base::Transaction, vente_id: &str, dossier: &str) -> Result<&'static str, String> {
    let total_vente: i64 = tx
        .lire_une(
            "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS BIGINT)
             FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
            &parametres![vente_id, dossier],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    let total_paye: i64 = tx
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement WHERE vente_id = ?1 AND dossier_id = ?2",
            &parametres![vente_id, dossier],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    Ok(match crate::coeur::calcul::statut_vente(total_vente, total_paye) {
        crate::coeur::calcul::StatutVente::Payee => "payee",
        crate::coeur::calcul::StatutVente::PartiellementPayee => "partiellement_payee",
        crate::coeur::calcul::StatutVente::CreanceOuverte => "creance_ouverte",
    })
}

/// Consomme les avoirs du plus ancien au plus recent (D5). Rend le
/// montant applique.
pub fn appliquer_avoir_vente_sur_base(
    base: &mut Base,
    vente_id: String,
    client_id: String,
    montant_demande: i64,
) -> Result<i64, String> {
    let dossier = base.dossier().to_string();
    let maintenant = maintenant_iso();
    let auteur_id = crate::argent::id_utilisateur_courant_sur(base);

    // D40 : pas d'avoir au client de passage.
    let generique: i64 = base
        .lire_une(
            "SELECT est_generique FROM client WHERE id = ?1 AND dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    if generique != 0 {
        return Err("Pas d'avoir pour un client comptant.".to_string());
    }

    let mut tx = base.transaction().map_err(|e| e.0)?;
    // La vente se LIT avant de consommer (A1) : elle est de ce client, et
    // l'avoir n'en paie que ce qu'elle doit.
    let (statut_vente, total_vente, deja_paye) = tx
        .lire_une(
            "SELECT v.statut,
                    CAST(COALESCE((SELECT SUM(prix_pratique * quantite) FROM ligne_vente WHERE vente_id = v.id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(montant) FROM paiement WHERE vente_id = v.id), 0) AS BIGINT)
             FROM vente v WHERE v.id = ?1 AND v.client_id = ?2 AND v.dossier_id = ?3",
            &parametres![vente_id.clone(), client_id.clone(), dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?, r.get::<i64>(2)?)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Cette vente n'est pas de ce client.".to_string())?;
    let montant_demande =
        crate::coeur::annulations::avoir_applicable(&statut_vente, total_vente, deja_paye, montant_demande)?;

    let avoirs: Vec<(String, i64, Option<String>)> = tx
        .lire_plusieurs(
            "SELECT id, montant, piece_id FROM avoir
             WHERE client_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2
             ORDER BY cree_le ASC",
            &parametres![client_id.clone(), dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?, r.get::<Option<String>>(2)?)),
        )
        .map_err(|e| e.0)?;

    let mut reste_a_consommer = montant_demande;
    let mut total_applique: i64 = 0;
    for (avoir_id, montant_avoir, piece_avoir) in avoirs {
        if reste_a_consommer <= 0 {
            break;
        }
        tx.executer(
            "UPDATE avoir SET statut = 'consomme', vente_utilisation_id = ?1
             WHERE id = ?2 AND dossier_id = ?3",
            &parametres![vente_id.clone(), avoir_id, dossier.clone()],
        )
        .map_err(|e| e.0)?;
        if montant_avoir <= reste_a_consommer {
            total_applique += montant_avoir;
            reste_a_consommer -= montant_avoir;
        } else {
            // Le solde herite du piece_id (D44).
            tx.executer(
                "INSERT INTO avoir
                 (id, client_id, piece_id, montant, statut, cree_le, origine, dossier_id)
                 VALUES (?1, ?2, CAST(?3 AS TEXT), ?4, 'ouvert', ?5, 'avoir_solde', ?6)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(), client_id.clone(), piece_avoir,
                    montant_avoir - reste_a_consommer, maintenant.clone(), dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
            total_applique += reste_a_consommer;
            reste_a_consommer = 0;
        }
    }

    if total_applique > 0 {
        tx.executer(
            "INSERT INTO paiement
             (id, vente_id, montant, mode, date_paiement, auteur_id, cree_le, cree_par, origine, dossier_id)
             VALUES (?1, ?2, ?3, 'avoir', ?4, ?5, ?4, ?5, 'app', ?6)",
            &parametres![uuid::Uuid::new_v4().to_string(), vente_id.clone(), total_applique, maintenant.clone(), auteur_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
        let statut = statut_vente_apres(&mut tx, &vente_id, &dossier)?;
        tx.executer(
            "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
            &parametres![statut, maintenant.clone(), vente_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
        // D41 : un avoir qui laisse 5 F au plus solde la vente, ici.
        crate::creances::solder_residu_sur(&mut tx, &vente_id, &auteur_id, &maintenant)?;
        let _ = tx.executer(
            "INSERT INTO journal
             (id, type_evenement, entite_type, entite_id, auteur_id,
              nouveau_valeur, origine, date_evenement, dossier_id)
             VALUES (?1, 'avoir_applique', 'vente', ?2, ?3, ?4, 'app', ?5, ?6)",
            &parametres![
                uuid::Uuid::new_v4().to_string(), vente_id, auteur_id,
                format!(r#"{{"montant_avoir":{}}}"#, total_applique), maintenant, dossier
            ],
        );
    }
    tx.valider().map_err(|e| e.0)?;
    Ok(total_applique)
}

pub fn chercher_article_par_code_barre_sur_base(
    base: &mut Base,
    code_barre: String,
) -> Result<Option<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    // Repli sur n'importe quel magasin actif du dossier.
    let depot_id: String = base
        .lire_une(
            "SELECT id FROM depot WHERE actif = 1 AND dossier_id = ?1
             ORDER BY est_defaut DESC, nom LIMIT 1",
            &parametres![dossier.clone()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Aucun magasin actif".to_string())?;

    // Le code peut designer l'ARTICLE ou une UNITE precise (D45).
    let Some((art_id, art_nom, unite_base, stock, unite_scannee)) = base
        .lire_une(
            "SELECT a.id, a.nom, a.unite_base, COALESCE(sd.quantite, 0),
                    (SELECT uv.id FROM unite_vente uv
                     WHERE uv.code_barre = ?1 AND uv.actif = 1 LIMIT 1)
             FROM article a
             LEFT JOIN stock_depot sd ON sd.article_id = a.id AND sd.depot_id = ?2 AND sd.dossier_id = ?3
             WHERE (a.code_barre = ?1
                    OR a.id = (SELECT uv.article_id FROM unite_vente uv
                               WHERE uv.code_barre = ?1 AND uv.actif = 1 LIMIT 1))
               AND a.actif = 1
             LIMIT 1",
            &parametres![code_barre, depot_id, dossier],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<f64>(3)?, r.get::<Option<String>>(4)?)),
        )
        .map_err(|e| e.0)?
    else {
        return Ok(None);
    };

    let unites: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT id, libelle, facteur, prix_reference FROM unite_vente
             WHERE article_id = ?1 AND actif = 1 ORDER BY facteur ASC",
            &parametres![art_id.clone()],
            |r| {
                Ok(serde_json::json!({
                    "id":             r.get::<String>(0)?,
                    "libelle":        r.get::<String>(1)?,
                    "facteur":        r.get::<f64>(2)?,
                    "prix_reference": r.get::<i64>(3)?,
                }))
            },
        )
        .map_err(|e| e.0)?;
    if unites.is_empty() {
        return Err(format!("L'article « {} » n'a aucune unité de vente.", art_nom));
    }
    Ok(Some(serde_json::json!({
        "id":         art_id,
        "nom":        art_nom,
        "unite_base": unite_base,
        "stock":      stock,
        "unites":     unites,
        "unite_scannee_id": unite_scannee,
    })))
}

pub fn sauvegarder_config_scanner_sur_base(base: &mut Base, actif: bool) -> Result<(), String> {
    base.executer(
        "INSERT INTO config_app (cle, valeur) VALUES ('scanner_actif', ?1)
         ON CONFLICT (cle) DO UPDATE SET valeur = ?1",
        &parametres![if actif { "1" } else { "0" }],
    )
    .map_err(|e| e.0)?;
    Ok(())
}

pub fn sauvegarder_code_barre_article_sur_base(
    base: &mut Base,
    article_id: String,
    code_barre: String,
) -> Result<(), String> {
    base.executer(
        "UPDATE article SET code_barre = ?1, modifie_le = ?2 WHERE id = ?3",
        &parametres![code_barre, maintenant_iso(), article_id],
    )
    .map_err(|e| e.0)?;
    Ok(())
}

pub fn lire_articles_avec_codes_barres_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    base.lire_plusieurs(
        "SELECT id, nom, unite_base, code_barre FROM article WHERE actif = 1 ORDER BY nom ASC",
        &[],
        |r| {
            Ok(serde_json::json!({
                "id":         r.get::<String>(0)?,
                "nom":        r.get::<String>(1)?,
                "unite_base": r.get::<String>(2)?,
                "code_barre": r.get::<Option<String>>(3)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Rembourse en especes un avoir client encore ouvert : un
/// DECAISSEMENT, caisse ouverte exigee (D46), credit recalcule ici.
pub fn rembourser_avoir_sur_base(
    base: &mut Base,
    piece_id: String,
    montant: i64,
    mode: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    if montant <= 0 {
        return Err("Le montant doit être positif".to_string());
    }
    let dossier = base.dossier().to_string();
    let maintenant = maintenant_iso();
    let role = utilisateur_role.as_deref().unwrap_or("patron");
    let auteur_id = crate::argent::id_utilisateur_par_role_sur(base, role);
    let session_id = crate::caisses::exiger_sur(base, None)?;

    let avoirs: Vec<(String, String, i64)> = base
        .lire_plusieurs(
            "SELECT a.id, a.client_id, a.montant FROM avoir a
             WHERE a.piece_id = ?1 AND a.statut = 'ouvert' AND a.dossier_id = ?2
             ORDER BY a.cree_le ASC",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?)),
        )
        .map_err(|e| e.0)?;
    let credit: i64 = avoirs.iter().map(|(_, _, m)| m).sum();
    if credit <= 0 {
        return Err("Cet avoir est déjà entièrement consommé ou remboursé.".to_string());
    }
    let a_rembourser = montant.min(credit);

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let mut reste = a_rembourser;
    let mut client_id = String::new();
    for (avoir_id, cli, montant_avoir) in &avoirs {
        if reste <= 0 {
            break;
        }
        client_id = cli.clone();
        if *montant_avoir <= reste {
            tx.executer(
                "UPDATE avoir SET statut = 'rembourse' WHERE id = ?1 AND dossier_id = ?2",
                &parametres![avoir_id.clone(), dossier.clone()],
            )
            .map_err(|e| e.0)?;
            reste -= montant_avoir;
        } else {
            tx.executer(
                "UPDATE avoir SET statut = 'rembourse', montant = ?1 WHERE id = ?2 AND dossier_id = ?3",
                &parametres![reste, avoir_id.clone(), dossier.clone()],
            )
            .map_err(|e| e.0)?;
            tx.executer(
                "INSERT INTO avoir
                 (id, client_id, piece_id, montant, statut, cree_le, origine, dossier_id)
                 VALUES (?1, ?2, ?3, ?4, 'ouvert', ?5, 'avoir_solde', ?6)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(), cli.clone(), piece_id.clone(),
                    montant_avoir - reste, maintenant.clone(), dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
            reste = 0;
        }
    }

    tx.executer(
        "INSERT INTO mouvement_caisse
         (id, session_id, sens, moyen, montant, motif,
          operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
         VALUES (?1,?2,'sortie',?3,?4,'remboursement',?5,?6,?6,?7,'app',?8)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), session_id, mode.clone(), a_rembourser,
            piece_id.clone(), maintenant.clone(), auteur_id.clone(), dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    let credit_restant: i64 = tx
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM avoir
             WHERE piece_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    if credit_restant <= 0 {
        let _ = tx.executer(
            "UPDATE piece_commerciale SET statut = 'paye', modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
            &parametres![maintenant.clone(), piece_id.clone(), dossier.clone()],
        );
    }
    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'avoir_rembourse','piece',?2,?3,?4,'app',?5,?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), piece_id, auteur_id,
            format!(r#"{{"montant":{},"mode":"{}","client":"{}"}}"#, a_rembourser, mode, client_id),
            maintenant, dossier
        ],
    );
    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "montant_rembourse": a_rembourser,
        "credit_restant":    credit_restant,
        "solde":             credit_restant <= 0,
    }))
}

// =====================================================================
//  L'AVOIR ACCORDE — sans marchandise en face
// =====================================================================
//
// Un geste commercial, un dedommagement, une remise apres coup : le
// client n'a rien rendu, on lui doit quand meme. L'avoir existant nait
// d'un RETOUR et porte une ligne d'article ; celui-ci n'en a pas. Il
// entre dans le credit ouvert du client exactement comme les autres
// (table `avoir`, statut 'ouvert') et porte sa piece `avoir_client`,
// numerotee, pour le journal des pieces.
//
// Pas de ligne_piece : la table exige un article. La piece porte donc
// le montant dans sa note et le credit vit dans `avoir.montant`. Ce
// qu'il faut savoir : dans la liste des pieces, le « reste » d'un AVC
// est le credit ouvert (D44), pas la somme des lignes — c'est ce qui
// rend cet avoir lisible malgre l'absence de ligne.

fn valider_avoir_accorde(montant: i64, motif: &str) -> Result<(), String> {
    if montant <= 0 {
        return Err("Le montant doit être positif".to_string());
    }
    if motif.trim().is_empty() {
        return Err("Un avoir accordé porte un motif : c'est ce qui le justifie au journal.".to_string());
    }
    Ok(())
}

/// Accorde un avoir sans marchandise. Rend `{ numero, avoir_id, piece_id }`.
pub fn accorder_avoir_client(
    conn: &rusqlite::Connection,
    client_id: String,
    montant: i64,
    motif: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    valider_avoir_accorde(montant, &motif)?;
    // D40 : pas de credit au client de passage — il n'a pas d'identite.
    if crate::utils::est_client_generique(conn, &client_id) {
        return Err("Pas d'avoir pour un client comptant. Créer ou sélectionner le client d'abord.".to_string());
    }
    let role = utilisateur_role.as_deref().unwrap_or("patron");
    let auteur_id = crate::argent::id_utilisateur_par_role(conn, role);
    let maintenant = maintenant_iso();

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let numero = crate::argent::reserver_numero(&tx, "avoir_client")?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let avoir_id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          auteur_id, date_piece, remise_globale, note,
          cree_le, modifie_le, origine)
         VALUES (?1,'avoir_client',?2,'emis','client',?3,?4,?5,0.0,?6,?5,?5,'geste')",
        rusqlite::params![
            piece_id, numero, client_id, auteur_id, maintenant,
            format!("Avoir accordé — {} — {} F", motif.trim(), montant)
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO avoir
         (id, client_id, retour_id, piece_id, montant, statut, cree_le, origine)
         VALUES (?1, ?2, NULL, ?3, ?4, 'ouvert', ?5, 'app')",
        rusqlite::params![avoir_id, client_id, piece_id, montant, maintenant],
    )
    .map_err(|e| e.to_string())?;
    let _ = tx.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1, 'avoir_accorde', 'client', ?2, ?3, ?4, 'app', ?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(), client_id, auteur_id,
            serde_json::json!({ "montant": montant, "motif": motif.trim(), "numero": numero }).to_string(),
            maintenant
        ],
    );
    tx.commit().map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "numero": numero, "avoir_id": avoir_id, "piece_id": piece_id }))
}

/// Meme geste, sur `Base`.
pub fn accorder_avoir_client_sur_base(
    base: &mut crate::base::Base,
    client_id: String,
    montant: i64,
    motif: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    valider_avoir_accorde(montant, &motif)?;
    let dossier = base.dossier().to_string();
    let generique: i64 = base
        .lire_une(
            "SELECT est_generique FROM client WHERE id = ?1 AND dossier_id = ?2",
            &crate::parametres![client_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Client introuvable".to_string())?;
    if generique != 0 {
        return Err("Pas d'avoir pour un client comptant. Créer ou sélectionner le client d'abord.".to_string());
    }
    let role = utilisateur_role.as_deref().unwrap_or("patron");
    let auteur_id = crate::argent::id_utilisateur_par_role_sur(base, role);
    let maintenant = maintenant_iso();

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let numero = crate::argent::reserver_numero_sur(&mut tx, "avoir_client")?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let avoir_id = uuid::Uuid::new_v4().to_string();
    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          auteur_id, date_piece, remise_globale, note,
          cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,'avoir_client',?2,'emis','client',?3,?4,?5,0.0,?6,?5,?5,'geste',?7)",
        &crate::parametres![
            piece_id.clone(), numero.clone(), client_id.clone(), auteur_id.clone(), maintenant.clone(),
            format!("Avoir accordé — {} — {} F", motif.trim(), montant), dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    tx.executer(
        "INSERT INTO avoir
         (id, client_id, retour_id, piece_id, montant, statut, cree_le, origine, dossier_id)
         VALUES (?1, ?2, NULL, ?3, ?4, 'ouvert', ?5, 'app', ?6)",
        &crate::parametres![avoir_id.clone(), client_id.clone(), piece_id.clone(), montant, maintenant.clone(), dossier.clone()],
    )
    .map_err(|e| e.0)?;
    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1, 'avoir_accorde', 'client', ?2, ?3, ?4, 'app', ?5, ?6)",
        &crate::parametres![
            uuid::Uuid::new_v4().to_string(), client_id, auteur_id,
            serde_json::json!({ "montant": montant, "motif": motif.trim(), "numero": numero }).to_string(),
            maintenant, dossier
        ],
    );
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "numero": numero, "avoir_id": avoir_id, "piece_id": piece_id }))
}
