//! Journal de la journée — reprend la structure du cahier tenu sous Excel.
//!
//! Sections :
//!   1. Détail des ventes du jour (date, client, article, PU, qté, montant)
//!   2. Hors du jour — encaissements sur des ventes antérieures
//!      (acomptes et soldes), qui ne sont PAS du chiffre d'affaires
//!      du jour mais bien de l'argent reçu aujourd'hui
//!   3. Situation non payée — reste dû par client
//!   4. Entrées / achats marchandises
//!   5. Retours marchandises (client, fournisseur, echange)
//!   5 bis. Mouvements de stock sans effet monetaire —
//!      entrees manuelles, ajustements, transferts
//!   6. Dépenses, ventilées par poste
//!   7. Récapitulatif de caisse
//!
//! La distinction ventes du jour / encaissements du jour est le point
//! central : additionner les deux compterait deux fois une vente à
//! crédit encaissée plus tard.


// =====================================================================
//  ANOMALIES — ce que le noyau constate sans pouvoir le corriger
// =====================================================================
//
// Un montant qui ne peut etre ni impute ni rendu, un lien qui n'a pas
// pu s'ecrire : avant, une ligne `eprintln!` que personne ne lisait
// (stderr, sans console). Une anomalie est un evenement du journal,
// type `anomalie`, et le cahier du jour la montre en rouge. Elle
// s'ecrit dans la transaction en cours quand il y en a une : si le
// geste est annule, l'anomalie l'est aussi — elle n'a pas eu lieu.

/// Enregistre une anomalie sur `entite_type` / `entite_id`. `detail`
/// dit ce qui s'est passe (un `message` lisible, plus les chiffres).
/// Ne fait jamais echouer l'appelant : une anomalie qui ne s'ecrit pas
/// n'est pas une raison de refuser la vente.
pub fn anomalie(
    conn: &rusqlite::Connection,
    entite_type: &str,
    entite_id: &str,
    auteur_id: Option<&str>,
    detail: serde_json::Value,
) {
    let _ = conn.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1, 'anomalie', ?2, ?3, ?4, ?5, 'app', ?6)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            entite_type,
            entite_id,
            auteur_id,
            detail.to_string(),
            crate::utils::maintenant_iso()
        ],
    );
}

/// Meme chose sur `Base` ou dans une transaction.
pub fn anomalie_sur(
    acces: &mut impl crate::base::Acces,
    entite_type: &str,
    entite_id: &str,
    auteur_id: Option<&str>,
    detail: serde_json::Value,
) {
    let dossier = acces.dossier().to_string();
    let _ = acces.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1, 'anomalie', ?2, ?3, ?4, ?5, 'app', ?6, ?7)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            entite_type.to_string(),
            entite_id.to_string(),
            auteur_id.map(|s| s.to_string()),
            detail.to_string(),
            crate::utils::maintenant_iso(),
            dossier
        ],
    );
}

/// Une anomalie telle que le cahier la montre.
fn ligne_anomalie(date: String, entite_type: String, entite_id: String, detail: Option<String>) -> serde_json::Value {
    let detail: serde_json::Value = detail
        .and_then(|d| serde_json::from_str(&d).ok())
        .unwrap_or(serde_json::Value::Null);
    let message = detail
        .get("message")
        .and_then(|m| m.as_str())
        .unwrap_or("Anomalie sans description")
        .to_string();
    serde_json::json!({
        "date": date,
        "entite_type": entite_type,
        "entite_id": entite_id,
        "message": message,
        "detail": detail,
    })
}

/// Date au format AAAA-MM-JJ. `None` = aujourd'hui.
/// Les retours dates du jour ?1 (montant rendu, TTC), sur les ventes du
/// magasin ?2 (NULL : tous), l'echange ?3 mis a part (D53).
const SQL_RETOURS_DU_JOUR: &str =
    "SELECT CAST(COALESCE(SUM(rt.montant_credit), 0) AS BIGINT)
     FROM retour rt
     JOIN vente v ON v.id = rt.vente_id
     WHERE SUBSTR(rt.date_retour, 1, 10) = ?1
       AND v.statut != 'annulee'
       AND rt.mode_resolution <> ?3
       AND (CAST(?2 AS TEXT) IS NULL OR v.depot_id = ?2)";

/// Le chiffre du jour, TTC et HT, net des retours du jour (D53) : un
/// retour rend son montant TTC, et sa part HT est ce montant moins la
/// TVA qu'il rend (`coeur::tva`).
fn ca_du_jour(ventes: i64, ventes_ht: i64, retours: i64, tva_rendue: i64) -> (i64, i64) {
    use crate::coeur::calcul::ca_net;
    (ca_net(ventes, retours), ca_net(ventes_ht, retours - tva_rendue))
}

/// Une vente impayee du cahier : « paye » est l'argent recu, la dette
/// eteinte par un retour va dans « rendu » (D53) ; le reste les compte
/// tous les deux.
fn ligne_impayee(client: String, date_vente: String, total: i64, tout_paye: i64, eteint: i64) -> serde_json::Value {
    serde_json::json!({
        "client":     client,
        "date_vente": date_vente,
        "total":      total,
        "rendu":      eteint,
        "paye":       crate::coeur::calcul::encaisse(tout_paye, eteint),
        "reste":      crate::coeur::calcul::reste_exigible(total, tout_paye),
    })
}

pub fn jour(date: &Option<String>) -> String {
    match date {
        Some(d) if !d.is_empty() => d.clone(),
        _ => chrono::Local::now().format("%Y-%m-%d").to_string(),
    }
}

pub fn lire_journal_du_jour(
    conn: &rusqlite::Connection,
    date: Option<String>,
    // Depot actif. None = journal consolide, tous magasins.
    depot_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let j = jour(&date);
    let dep: Option<String> = match depot_id {
        Some(d) if !d.is_empty() => Some(d),
        _ => None,
    };

    // -----------------------------------------------------------------
    //  1. Ventes du jour, ligne par ligne
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT v.date_vente, c.nom, a.nom, u.libelle,
                lv.prix_pratique, lv.quantite,
                CAST(lv.prix_pratique * lv.quantite AS INTEGER),
                COALESCE(lv.montant_tva, 0),
                v.mode_reglement, p.numero
         FROM ligne_vente lv
         JOIN vente v ON v.id = lv.vente_id
         JOIN client c ON c.id = v.client_id
         JOIN article a ON a.id = lv.article_id
         JOIN unite_vente u ON u.id = lv.unite_vente_id
         LEFT JOIN piece_commerciale p ON p.id = v.piece_id
         WHERE DATE(v.date_vente) = ?1 AND v.statut != 'annulee'
           AND (?2 IS NULL OR v.depot_id = ?2)
         ORDER BY v.date_vente"
    ).map_err(|e| e.to_string())?;

    let ventes: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j, dep], |r| {
            let ttc: i64 = r.get(6)?;
            let tva: i64 = r.get(7)?;
            Ok(serde_json::json!({
                "date":        r.get::<_, String>(0)?,
                "client":      r.get::<_, String>(1)?,
                "description": r.get::<_, String>(2)?,
                "unite":       r.get::<_, String>(3)?,
                "prix_unitaire": r.get::<_, i64>(4)?,
                "quantite":    r.get::<_, f64>(5)?,
                "montant_ttc": ttc,
                "montant_ht":  ttc - tva,
                "mode":        r.get::<_, String>(8)?,
                "numero":      r.get::<_, Option<String>>(9)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    let ventes_jour: i64 = ventes.iter()
        .filter_map(|v| v["montant_ttc"].as_i64()).sum();
    let ventes_jour_ht: i64 = ventes.iter()
        .filter_map(|v| v["montant_ht"].as_i64()).sum();

    // D53 : le chiffre du jour est net des retours dates du jour (hors
    // echange), comme le tableau de bord ; sa part HT deduit la TVA rendue.
    let retours_jour: i64 = conn.query_row(
        SQL_RETOURS_DU_JOUR,
        rusqlite::params![j, dep, crate::coeur::calcul::RETOUR_HORS_CA],
        |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    let tva_rendue: i64 = crate::rapports::tva_des_retours_conn(conn, &j, dep.clone(), |d| d.starts_with(j.as_str()))?
        .iter().map(|t| t.tva).sum();
    let (ca_jour, ca_jour_ht) = ca_du_jour(ventes_jour, ventes_jour_ht, retours_jour, tva_rendue);

    // -----------------------------------------------------------------
    //  2. Hors du jour — encaissements sur ventes antérieures
    // -----------------------------------------------------------------
    // D53 : la dette eteinte par un retour n'est pas un encaissement.
    let mut st = conn.prepare(
        "SELECT c.nom, p.montant, p.mode, p.date_paiement, v.date_vente,
                CAST(COALESCE((SELECT SUM(lv.prix_pratique * lv.quantite)
                   FROM ligne_vente lv WHERE lv.vente_id = v.id), 0) AS INTEGER),
                CAST(COALESCE((SELECT SUM(p2.montant)
                   FROM paiement p2 WHERE p2.vente_id = v.id), 0) AS INTEGER)
         FROM paiement p
         JOIN vente v ON v.id = p.vente_id
         JOIN client c ON c.id = v.client_id
         WHERE DATE(p.date_paiement) = ?1
           AND DATE(v.date_vente) <> ?1
           AND (?2 IS NULL OR v.depot_id = ?2)
           AND p.mode <> ?3
         ORDER BY p.date_paiement"
    ).map_err(|e| e.to_string())?;

    let hors_jour: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j, dep, crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR], |r| {
            let total: i64 = r.get(5)?;
            let paye: i64 = r.get(6)?;
            Ok(serde_json::json!({
                "client":     r.get::<_, String>(0)?,
                "montant":    r.get::<_, i64>(1)?,
                "mode":       r.get::<_, String>(2)?,
                "date":       r.get::<_, String>(3)?,
                "date_vente": r.get::<_, String>(4)?,
                // Solde si la vente est desormais entierement reglee,
                // acompte sinon — c'est la distinction du cahier.
                "type":       if paye >= total { "solde" } else { "acompte" },
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    let total_hors_jour: i64 = hors_jour.iter()
        .filter_map(|h| h["montant"].as_i64()).sum();

    // -----------------------------------------------------------------
    //  3. Situation non payée (toutes créances ouvertes)
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT c.nom, v.date_vente,
                CAST(COALESCE((SELECT SUM(lv.prix_pratique * lv.quantite)
                   FROM ligne_vente lv WHERE lv.vente_id = v.id), 0) AS INTEGER),
                CAST(COALESCE((SELECT SUM(p.montant)
                   FROM paiement p WHERE p.vente_id = v.id), 0) AS INTEGER),
                CAST(COALESCE((SELECT SUM(p.montant)
                   FROM paiement p WHERE p.vente_id = v.id AND p.mode = ?2), 0) AS INTEGER)
         FROM vente v
         JOIN client c ON c.id = v.client_id
         WHERE v.statut IN ('creance_ouverte','partiellement_payee')
           AND c.est_generique = 0
           AND (?1 IS NULL OR v.depot_id = ?1)
         ORDER BY v.date_vente"
    ).map_err(|e| e.to_string())?;

    let impayes: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![dep, crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR], |r| {
        Ok(ligne_impayee(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    // Un residu (D41) n'est pas un impaye.
    let impayes: Vec<_> = impayes.into_iter().filter(|i| i["reste"] != 0).collect();
    let total_impayes: i64 = impayes.iter()
        .filter_map(|i| i["reste"].as_i64()).sum();

    // -----------------------------------------------------------------
    //  4. Entrées / achats marchandises
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT COALESCE(f.nom, 'Sans fournisseur'), a.nom,
                ms.quantite_delta,
                COALESCE(ms.prix_achat_unitaire, a.dernier_prix_achat, 0),
                ms.date_mouvement
         FROM mouvement_stock ms
         JOIN article a ON a.id = ms.article_id
         LEFT JOIN fournisseur f ON f.id = ms.fournisseur_id
         WHERE ms.type_mouvement = 'achat'
           AND DATE(ms.date_mouvement) = ?1
           AND (?2 IS NULL OR ms.depot_id = ?2)
         ORDER BY ms.date_mouvement"
    ).map_err(|e| e.to_string())?;

    let achats: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j, dep], |r| {
            let qte: f64 = r.get(2)?;
            let pu: i64 = r.get(3)?;
            Ok(serde_json::json!({
                "fournisseur": r.get::<_, String>(0)?,
                "description": r.get::<_, String>(1)?,
                "quantite":    qte,
                "prix_unitaire": pu,
                "montant":     (pu as f64 * qte).round() as i64,
                "date":        r.get::<_, String>(4)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    let total_achats: i64 = achats.iter()
        .filter_map(|a| a["montant"].as_i64()).sum();

    // -----------------------------------------------------------------
    //  5. Retours marchandises — client et fournisseur
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        // 'echange' inclus : la sortie du remplacement n'apparaissait
        // nulle part, on ne voyait que l'article rendu.
        "SELECT CASE ms.type_mouvement
                     WHEN 'retour' THEN 'client'
                     WHEN 'echange' THEN 'echange'
                     ELSE 'fournisseur' END,
                COALESCE(f.nom, c.nom, '—'), a.nom,
                ABS(ms.quantite_delta),
                COALESCE(ms.prix_achat_unitaire, a.dernier_prix_achat, 0),
                ms.date_mouvement
         FROM mouvement_stock ms
         JOIN article a ON a.id = ms.article_id
         LEFT JOIN fournisseur f ON f.id = ms.fournisseur_id
         LEFT JOIN retour ret ON ret.id = ms.operation_id
         LEFT JOIN vente v ON v.id = ret.vente_id
         LEFT JOIN client c ON c.id = v.client_id
         WHERE ms.type_mouvement IN ('retour','retour_fournisseur','echange')
           AND DATE(ms.date_mouvement) = ?1
           AND (?2 IS NULL OR ms.depot_id = ?2)
         ORDER BY ms.date_mouvement"
    ).map_err(|e| e.to_string())?;

    let retours: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j, dep], |r| {
            let qte: f64 = r.get(3)?;
            let pu: i64 = r.get(4)?;
            Ok(serde_json::json!({
                "sens":        r.get::<_, String>(0)?,
                "tiers":       r.get::<_, String>(1)?,
                "description": r.get::<_, String>(2)?,
                "quantite":    qte,
                "prix_unitaire": pu,
                "montant":     (pu as f64 * qte).round() as i64,
                "date":        r.get::<_, String>(5)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    // -----------------------------------------------------------------
    //  5 bis. Mouvements de stock sans effet monetaire
    //
    //  Entrees manuelles, ajustements d'inventaire, transferts. Aucun
    //  n'apparaissait dans le journal : de la marchandise bougeait sans
    //  laisser de trace de la journee. Ils sont tenus a l'ecart des
    //  totaux — rien n'a ete facture, ni encaisse, ni decaisse.
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT ms.type_mouvement, a.nom, ms.quantite_delta,
                COALESCE(ms.motif, ''), d.nom,
                COALESCE(u.nom, '—'), ms.date_mouvement
         FROM mouvement_stock ms
         JOIN article a ON a.id = ms.article_id
         JOIN depot d ON d.id = ms.depot_id
         LEFT JOIN utilisateur u ON u.id = ms.auteur_id
         -- 'livraison' et 'reception' incluses : ce sont des
         -- mouvements du jour comme les autres, et les omettre les
         -- rendrait invisibles au commercant qui relit sa journee —
         -- exactement ce qui etait arrive a echange, ajustement et
         -- transfert.
         WHERE ms.type_mouvement IN
               ('entree','ajustement','transfert','livraison','reception')
           AND DATE(ms.date_mouvement) = ?1
           AND (?2 IS NULL OR ms.depot_id = ?2)
         ORDER BY ms.date_mouvement"
    ).map_err(|e| e.to_string())?;

    let mouvements: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j, dep], |r| {
            let t: String = r.get(0)?;
            let delta: f64 = r.get(2)?;
            Ok(serde_json::json!({
                "type":        t,
                "libelle":     crate::coeur::stock::libelle(&t),
                "description": r.get::<_, String>(1)?,
                "quantite":    delta.abs(),
                // Le signe tranche pour l'ajustement et le transfert :
                // leur type ne dit pas le sens (coeur::stock).
                "entrant":     delta > 0.0,
                "motif":       r.get::<_, String>(3)?,
                "depot":       r.get::<_, String>(4)?,
                "auteur":      r.get::<_, String>(5)?,
                "date":        r.get::<_, String>(6)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    // -----------------------------------------------------------------
    //  5 ter. Ventes a decouvert du jour
    //
    //  Marchandise sortie au-dela du stock connu. Chacune signale soit
    //  un stock faux, soit une entree non saisie — c'est le signal qui
    //  dit quand aller regulariser, avant que l'ecart ne grossisse.
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT a.nom, a.unite_base, lv.quantite, COALESCE(c.nom, '—')
         FROM ligne_vente lv
         JOIN vente v ON v.id = lv.vente_id
         JOIN article a ON a.id = lv.article_id
         LEFT JOIN client c ON c.id = v.client_id
         WHERE lv.vente_a_decouvert = 1
           AND DATE(v.date_vente) = ?1
           AND v.statut <> 'annulee'
           AND (?2 IS NULL OR lv.depot_source_id = ?2)
         ORDER BY v.date_vente"
    ).map_err(|e| e.to_string())?;

    let decouverts: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j, dep], |r| {
            Ok(serde_json::json!({
                "article":    r.get::<_, String>(0)?,
                "unite_base": r.get::<_, String>(1)?,
                "quantite":   r.get::<_, f64>(2)?,
                "client":     r.get::<_, String>(3)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    // -----------------------------------------------------------------
    //  6. Dépenses du jour, ventilées
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT COALESCE(libelle, '—'), COALESCE(categorie, 'autre'),
                moyen, montant, date_mouvement
         FROM mouvement_caisse
         WHERE motif = 'depense' AND DATE(date_mouvement) = ?1
         ORDER BY date_mouvement"
    ).map_err(|e| e.to_string())?;

    let depenses: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j], |r| {
            Ok(serde_json::json!({
                "libelle":   r.get::<_, String>(0)?,
                "categorie": r.get::<_, String>(1)?,
                "moyen":     r.get::<_, String>(2)?,
                "montant":   r.get::<_, i64>(3)?,
                "date":      r.get::<_, String>(4)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    let total_depenses: i64 = depenses.iter()
        .filter_map(|d| d["montant"].as_i64()).sum();

    let mut par_cat: std::collections::BTreeMap<String, i64> =
        std::collections::BTreeMap::new();
    for d in &depenses {
        *par_cat.entry(d["categorie"].as_str().unwrap_or("autre").to_string())
            .or_insert(0) += d["montant"].as_i64().unwrap_or(0);
    }
    let depenses_par_categorie: Vec<serde_json::Value> = par_cat.into_iter()
        .map(|(c, m)| serde_json::json!({ "categorie": c, "montant": m }))
        .collect();

    // -----------------------------------------------------------------
    //  7. Règlements fournisseur du jour
    // -----------------------------------------------------------------
    let reglements_fournisseur: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
         FROM paiement_fournisseur WHERE DATE(date_paiement) = ?1",
        rusqlite::params![j], |r| r.get(0),
    ).unwrap_or(0);

    // -----------------------------------------------------------------
    //  8. Caisse : encaissements du jour par moyen
    // -----------------------------------------------------------------
    let mut st = conn.prepare(
        "SELECT moyen,
                CAST(COALESCE(SUM(CASE WHEN sens='entree' THEN montant END),0) AS INTEGER),
                CAST(COALESCE(SUM(CASE WHEN sens='sortie' THEN montant END),0) AS INTEGER)
         FROM mouvement_caisse
         WHERE DATE(date_mouvement) = ?1
         GROUP BY moyen ORDER BY moyen"
    ).map_err(|e| e.to_string())?;

    let caisse_par_moyen: Vec<serde_json::Value> = st.query_map(
        rusqlite::params![j], |r| {
            Ok(serde_json::json!({
                "moyen":   r.get::<_, String>(0)?,
                "entrees": r.get::<_, i64>(1)?,
                "sorties": r.get::<_, i64>(2)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    // Encaissements du jour, toutes ventes confondues : ni l'avoir ni la
    // dette eteinte par un retour (D53) ne sont de l'argent recu.
    let encaisse_jour: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
         FROM paiement WHERE DATE(date_paiement) = ?1 AND mode <> 'avoir' AND mode <> ?2",
        rusqlite::params![j, crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR], |r| r.get(0),
    ).unwrap_or(0);

    // Les anomalies du jour : ce que le noyau n'a pas su faire
    // proprement et qu'il faut regarder.
    let mut st = conn.prepare(
        "SELECT date_evenement, entite_type, entite_id, nouveau_valeur
         FROM journal
         WHERE type_evenement = 'anomalie' AND SUBSTR(date_evenement, 1, 10) = ?1
         ORDER BY date_evenement"
    ).map_err(|e| e.to_string())?;
    let anomalies: Vec<serde_json::Value> = st.query_map(rusqlite::params![j], |r| {
        Ok(ligne_anomalie(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    }).map_err(|e| e.to_string())?
    .filter_map(|r| r.ok()).collect();

    Ok(serde_json::json!({
        "date": j,
        // null = journal consolide
        "depot_id": dep,
        "anomalies":  anomalies,
        "ventes":     ventes,
        "hors_jour":  hors_jour,
        "impayes":    impayes,
        "achats":     achats,
        "retours":    retours,
        "mouvements": mouvements,
        "decouverts": decouverts,
        "depenses":   depenses,
        "depenses_par_categorie": depenses_par_categorie,
        "caisse_par_moyen": caisse_par_moyen,
        "totaux": {
            // CA du jour = ventes emises aujourd'hui, payees ou non,
            // moins les retours du jour (D53). `ventes_jour` est le total
            // du detail des ventes.
            "ca_jour":        ca_jour,
            "ca_jour_ht":     ca_jour_ht,
            "ventes_jour":    ventes_jour,
            "ventes_jour_ht": ventes_jour_ht,
            "retours_jour":   retours_jour,
            // Encaisse du jour = argent reellement recu aujourd'hui,
            // y compris sur des ventes anterieures. Les deux ne se
            // confondent pas et ne s'additionnent pas.
            "encaisse_jour":  encaisse_jour,
            "hors_jour":      total_hors_jour,
            "impayes":        total_impayes,
            "achats":         total_achats,
            "depenses":       total_depenses,
            "reglement_fournisseur": reglements_fournisseur,
            "nb_ventes":      ventes.len(),
            "nb_decouverts":  decouverts.len(),
        }
    }))
}

// =====================================================================
//  SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================
//
// Le cahier du jour, porte sur `Base`. `DATE(x) = ?1` devient
// `SUBSTR(x, 1, 10) = ?1` — les dates sont en texte ISO, et les deux
// moteurs savent en prendre les dix premiers caracteres. Chaque table
// cloisonnee porte son filtre.

use crate::base::Base;
use crate::parametres;

pub fn lire_journal_du_jour_sur_base(
    base: &mut Base,
    date: Option<String>,
    depot_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let j = jour(&date);
    let dep: Option<String> = depot_id.filter(|d| !d.is_empty());

    // ---- 1. Ventes du jour, ligne par ligne
    let ventes: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT v.date_vente, c.nom, a.nom, u.libelle,
                    lv.prix_pratique, lv.quantite,
                    CAST(lv.prix_pratique * lv.quantite AS BIGINT),
                    COALESCE(lv.montant_tva, 0),
                    v.mode_reglement, p.numero
             FROM ligne_vente lv
             JOIN vente v ON v.id = lv.vente_id
             JOIN client c ON c.id = v.client_id
             JOIN article a ON a.id = lv.article_id
             JOIN unite_vente u ON u.id = lv.unite_vente_id
             LEFT JOIN piece_commerciale p ON p.id = v.piece_id
             WHERE SUBSTR(v.date_vente, 1, 10) = ?1 AND v.statut != 'annulee'
               AND (CAST(?2 AS TEXT) IS NULL OR v.depot_id = ?2)
               AND v.dossier_id = ?3
             ORDER BY v.date_vente",
            &parametres![j.clone(), dep.clone(), dossier.clone()],
            |r| {
                let ttc: i64 = r.get::<i64>(6)?;
                let tva: i64 = r.get::<i64>(7)?;
                Ok(serde_json::json!({
                    "date":          r.get::<String>(0)?,
                    "client":        r.get::<String>(1)?,
                    "description":   r.get::<String>(2)?,
                    "unite":         r.get::<String>(3)?,
                    "prix_unitaire": r.get::<i64>(4)?,
                    "quantite":      r.get::<f64>(5)?,
                    "montant_ttc":   ttc,
                    "montant_ht":    ttc - tva,
                    "mode":          r.get::<String>(8)?,
                    "numero":        r.get::<Option<String>>(9)?,
                }))
            },
        )
        .map_err(|e| e.0)?;
    let ventes_jour: i64 = ventes.iter().filter_map(|v| v["montant_ttc"].as_i64()).sum();
    let ventes_jour_ht: i64 = ventes.iter().filter_map(|v| v["montant_ht"].as_i64()).sum();

    // D53 : net des retours dates du jour, comme le tableau de bord.
    let retours_jour: i64 = base
        .lire_une(
            &format!("{} AND rt.dossier_id = ?4", SQL_RETOURS_DU_JOUR),
            &parametres![j.clone(), dep.clone(), crate::coeur::calcul::RETOUR_HORS_CA, dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    let tva_rendue: i64 = crate::rapports::tva_des_retours_sur(base, &j, dep.clone(), |d| d.starts_with(j.as_str()))?
        .iter()
        .map(|t| t.tva)
        .sum();
    let (ca_jour, ca_jour_ht) = ca_du_jour(ventes_jour, ventes_jour_ht, retours_jour, tva_rendue);

    // ---- 2. Hors du jour : encaissements sur ventes anterieures (D53 :
    // la dette eteinte par un retour n'en est pas un).
    let hors_jour: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT c.nom, p.montant, p.mode, p.date_paiement, v.date_vente,
                    CAST(COALESCE((SELECT SUM(lv.prix_pratique * lv.quantite)
                       FROM ligne_vente lv WHERE lv.vente_id = v.id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(p2.montant)
                       FROM paiement p2 WHERE p2.vente_id = v.id), 0) AS BIGINT)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             JOIN client c ON c.id = v.client_id
             WHERE SUBSTR(p.date_paiement, 1, 10) = ?1
               AND SUBSTR(v.date_vente, 1, 10) <> ?1
               AND (CAST(?2 AS TEXT) IS NULL OR v.depot_id = ?2)
               AND p.dossier_id = ?3
               AND p.mode <> ?4
             ORDER BY p.date_paiement",
            &parametres![j.clone(), dep.clone(), dossier.clone(), crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR],
            |r| {
                let total: i64 = r.get::<i64>(5)?;
                let paye: i64 = r.get::<i64>(6)?;
                Ok(serde_json::json!({
                    "client":     r.get::<String>(0)?,
                    "montant":    r.get::<i64>(1)?,
                    "mode":       r.get::<String>(2)?,
                    "date":       r.get::<String>(3)?,
                    "date_vente": r.get::<String>(4)?,
                    "type":       if paye >= total { "solde" } else { "acompte" },
                }))
            },
        )
        .map_err(|e| e.0)?;
    let total_hors_jour: i64 = hors_jour.iter().filter_map(|h| h["montant"].as_i64()).sum();

    // ---- 3. Situation non payee
    let impayes: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT c.nom, v.date_vente,
                    CAST(COALESCE((SELECT SUM(lv.prix_pratique * lv.quantite)
                       FROM ligne_vente lv WHERE lv.vente_id = v.id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(p.montant)
                       FROM paiement p WHERE p.vente_id = v.id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(p.montant)
                       FROM paiement p WHERE p.vente_id = v.id AND p.mode = ?3), 0) AS BIGINT)
             FROM vente v
             JOIN client c ON c.id = v.client_id
             WHERE v.statut IN ('creance_ouverte','partiellement_payee')
               AND c.est_generique = 0
               AND (CAST(?1 AS TEXT) IS NULL OR v.depot_id = ?1)
               AND v.dossier_id = ?2
             ORDER BY v.date_vente",
            &parametres![dep.clone(), dossier.clone(), crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR],
            |r| {
                Ok(ligne_impayee(
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<i64>(2)?,
                    r.get::<i64>(3)?,
                    r.get::<i64>(4)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    // Un residu (D41) n'est pas un impaye.
    let impayes: Vec<_> = impayes.into_iter().filter(|i| i["reste"] != 0).collect();
    let total_impayes: i64 = impayes.iter().filter_map(|i| i["reste"].as_i64()).sum();

    // ---- 4. Entrees / achats marchandises
    let achats: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT COALESCE(f.nom, 'Sans fournisseur'), a.nom,
                    ms.quantite_delta,
                    COALESCE(ms.prix_achat_unitaire, a.dernier_prix_achat, 0),
                    ms.date_mouvement
             FROM mouvement_stock ms
             JOIN article a ON a.id = ms.article_id
             LEFT JOIN fournisseur f ON f.id = ms.fournisseur_id
             WHERE ms.type_mouvement = 'achat'
               AND SUBSTR(ms.date_mouvement, 1, 10) = ?1
               AND (CAST(?2 AS TEXT) IS NULL OR ms.depot_id = ?2)
               AND ms.dossier_id = ?3
             ORDER BY ms.date_mouvement",
            &parametres![j.clone(), dep.clone(), dossier.clone()],
            |r| {
                let qte: f64 = r.get::<f64>(2)?;
                let pu: i64 = r.get::<i64>(3)?;
                Ok(serde_json::json!({
                    "fournisseur":   r.get::<String>(0)?,
                    "description":   r.get::<String>(1)?,
                    "quantite":      qte,
                    "prix_unitaire": pu,
                    "montant":       (pu as f64 * qte).round() as i64,
                    "date":          r.get::<String>(4)?,
                }))
            },
        )
        .map_err(|e| e.0)?;
    let total_achats: i64 = achats.iter().filter_map(|a| a["montant"].as_i64()).sum();

    // ---- 5. Retours marchandises
    let retours: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT CASE ms.type_mouvement
                         WHEN 'retour' THEN 'client'
                         WHEN 'echange' THEN 'echange'
                         ELSE 'fournisseur' END,
                    COALESCE(f.nom, c.nom, '—'), a.nom,
                    ABS(ms.quantite_delta),
                    COALESCE(ms.prix_achat_unitaire, a.dernier_prix_achat, 0),
                    ms.date_mouvement
             FROM mouvement_stock ms
             JOIN article a ON a.id = ms.article_id
             LEFT JOIN fournisseur f ON f.id = ms.fournisseur_id
             LEFT JOIN retour ret ON ret.id = ms.operation_id
             LEFT JOIN vente v ON v.id = ret.vente_id
             LEFT JOIN client c ON c.id = v.client_id
             WHERE ms.type_mouvement IN ('retour','retour_fournisseur','echange')
               AND SUBSTR(ms.date_mouvement, 1, 10) = ?1
               AND (CAST(?2 AS TEXT) IS NULL OR ms.depot_id = ?2)
               AND ms.dossier_id = ?3
             ORDER BY ms.date_mouvement",
            &parametres![j.clone(), dep.clone(), dossier.clone()],
            |r| {
                let qte: f64 = r.get::<f64>(3)?;
                let pu: i64 = r.get::<i64>(4)?;
                Ok(serde_json::json!({
                    "sens":          r.get::<String>(0)?,
                    "tiers":         r.get::<String>(1)?,
                    "description":   r.get::<String>(2)?,
                    "quantite":      qte,
                    "prix_unitaire": pu,
                    "montant":       (pu as f64 * qte).round() as i64,
                    "date":          r.get::<String>(5)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    // ---- 5 bis. Mouvements sans effet monetaire
    let mouvements: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT ms.type_mouvement, a.nom, ms.quantite_delta,
                    COALESCE(ms.motif, ''), d.nom,
                    COALESCE(u.nom, '—'), ms.date_mouvement
             FROM mouvement_stock ms
             JOIN article a ON a.id = ms.article_id
             JOIN depot d ON d.id = ms.depot_id
             LEFT JOIN utilisateur u ON u.id = ms.auteur_id
             WHERE ms.type_mouvement IN
                   ('entree','ajustement','transfert','livraison','reception')
               AND SUBSTR(ms.date_mouvement, 1, 10) = ?1
               AND (CAST(?2 AS TEXT) IS NULL OR ms.depot_id = ?2)
               AND ms.dossier_id = ?3
             ORDER BY ms.date_mouvement",
            &parametres![j.clone(), dep.clone(), dossier.clone()],
            |r| {
                let t: String = r.get::<String>(0)?;
                let delta: f64 = r.get::<f64>(2)?;
                Ok(serde_json::json!({
                    "type":        t.clone(),
                    "libelle":     crate::coeur::stock::libelle(&t),
                    "description": r.get::<String>(1)?,
                    "quantite":    delta.abs(),
                    "entrant":     delta > 0.0,
                    "motif":       r.get::<String>(3)?,
                    "depot":       r.get::<String>(4)?,
                    "auteur":      r.get::<String>(5)?,
                    "date":        r.get::<String>(6)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    // ---- 5 ter. Ventes a decouvert du jour
    let decouverts: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT a.nom, a.unite_base, lv.quantite, COALESCE(c.nom, '—')
             FROM ligne_vente lv
             JOIN vente v ON v.id = lv.vente_id
             JOIN article a ON a.id = lv.article_id
             LEFT JOIN client c ON c.id = v.client_id
             WHERE lv.vente_a_decouvert = 1
               AND SUBSTR(v.date_vente, 1, 10) = ?1
               AND v.statut <> 'annulee'
               AND (CAST(?2 AS TEXT) IS NULL OR lv.depot_source_id = ?2)
               AND v.dossier_id = ?3
             ORDER BY v.date_vente",
            &parametres![j.clone(), dep.clone(), dossier.clone()],
            |r| {
                Ok(serde_json::json!({
                    "article":    r.get::<String>(0)?,
                    "unite_base": r.get::<String>(1)?,
                    "quantite":   r.get::<f64>(2)?,
                    "client":     r.get::<String>(3)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    // ---- 6. Depenses du jour
    let depenses: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT COALESCE(libelle, '—'), COALESCE(categorie, 'autre'),
                    moyen, montant, date_mouvement
             FROM mouvement_caisse
             WHERE motif = 'depense' AND SUBSTR(date_mouvement, 1, 10) = ?1
               AND dossier_id = ?2
             ORDER BY date_mouvement",
            &parametres![j.clone(), dossier.clone()],
            |r| {
                Ok(serde_json::json!({
                    "libelle":   r.get::<String>(0)?,
                    "categorie": r.get::<String>(1)?,
                    "moyen":     r.get::<String>(2)?,
                    "montant":   r.get::<i64>(3)?,
                    "date":      r.get::<String>(4)?,
                }))
            },
        )
        .map_err(|e| e.0)?;
    let total_depenses: i64 = depenses.iter().filter_map(|d| d["montant"].as_i64()).sum();
    let mut par_cat: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    for d in &depenses {
        *par_cat.entry(d["categorie"].as_str().unwrap_or("autre").to_string()).or_insert(0) +=
            d["montant"].as_i64().unwrap_or(0);
    }
    let depenses_par_categorie: Vec<serde_json::Value> = par_cat
        .into_iter()
        .map(|(c, m)| serde_json::json!({ "categorie": c, "montant": m }))
        .collect();

    // ---- 7. Reglements fournisseur du jour
    let reglements_fournisseur: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement_fournisseur WHERE SUBSTR(date_paiement, 1, 10) = ?1 AND dossier_id = ?2",
            &parametres![j.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    // ---- 8. Caisse par moyen
    let caisse_par_moyen: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT moyen,
                    CAST(COALESCE(SUM(CASE WHEN sens='entree' THEN montant END),0) AS BIGINT),
                    CAST(COALESCE(SUM(CASE WHEN sens='sortie' THEN montant END),0) AS BIGINT)
             FROM mouvement_caisse
             WHERE SUBSTR(date_mouvement, 1, 10) = ?1 AND dossier_id = ?2
             GROUP BY moyen ORDER BY moyen",
            &parametres![j.clone(), dossier.clone()],
            |r| {
                Ok(serde_json::json!({
                    "moyen":   r.get::<String>(0)?,
                    "entrees": r.get::<i64>(1)?,
                    "sorties": r.get::<i64>(2)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    let encaisse_jour: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement WHERE SUBSTR(date_paiement, 1, 10) = ?1 AND mode <> 'avoir'
               AND mode <> ?3 AND dossier_id = ?2",
            &parametres![j.clone(), dossier.clone(), crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    let anomalies: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT date_evenement, entite_type, entite_id, nouveau_valeur
             FROM journal
             WHERE type_evenement = 'anomalie' AND SUBSTR(date_evenement, 1, 10) = ?1
               AND dossier_id = ?2
             ORDER BY date_evenement",
            &parametres![j.clone(), dossier.clone()],
            |r| Ok(ligne_anomalie(r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<Option<String>>(3)?)),
        )
        .map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "date": j,
        "depot_id": dep,
        "anomalies":  anomalies,
        "ventes":     ventes,
        "hors_jour":  hors_jour,
        "impayes":    impayes,
        "achats":     achats,
        "retours":    retours,
        "mouvements": mouvements,
        "decouverts": decouverts,
        "depenses":   depenses,
        "depenses_par_categorie": depenses_par_categorie,
        "caisse_par_moyen": caisse_par_moyen,
        "totaux": {
            "ca_jour":        ca_jour,
            "ca_jour_ht":     ca_jour_ht,
            "ventes_jour":    ventes_jour,
            "ventes_jour_ht": ventes_jour_ht,
            "retours_jour":   retours_jour,
            "encaisse_jour":  encaisse_jour,
            "hors_jour":      total_hors_jour,
            "impayes":        total_impayes,
            "achats":         total_achats,
            "depenses":       total_depenses,
            "reglement_fournisseur": reglements_fournisseur,
            "nb_ventes":      ventes.len(),
            "nb_decouverts":  decouverts.len(),
        }
    }))
}
