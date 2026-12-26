//! Relances créances — historique, envoi WhatsApp, marquage.

use crate::utils::maintenant_iso;

// Le retard se calcule en Rust (`utils::jours_depuis`) et le filtre
// « en retard » s'applique apres lecture : `julianday` n'existe pas
// sur PostgreSQL, et une creance de plus de trente jours se compte
// aussi bien ici qu'en SQL.

use crate::base::Base;
use crate::parametres;

pub fn lire_creances_relances_sur_base(
    base: &mut Base,
    en_retard_seulement: Option<bool>,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let mut lignes: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT
                v.id, v.date_vente, v.statut,
                c.id, c.nom, c.code, c.telephone,
                p.numero,
                CAST(COALESCE(
                  (SELECT SUM(prix_pratique * quantite) FROM ligne_vente WHERE vente_id = v.id)
                , 0) AS BIGINT),
                CAST(COALESCE(
                  (SELECT SUM(montant) FROM paiement WHERE vente_id = v.id)
                , 0) AS BIGINT),
                (SELECT COUNT(*) FROM relance_creance rc WHERE rc.vente_id = v.id),
                (SELECT MAX(rc.date_relance) FROM relance_creance rc WHERE rc.vente_id = v.id),
                CAST(COALESCE(
                  (SELECT SUM(montant) FROM paiement WHERE vente_id = v.id AND mode = 'retour')
                , 0) AS BIGINT)
             FROM vente v
             JOIN client c ON c.id = v.client_id
             LEFT JOIN piece_commerciale p ON p.id = v.piece_id
             WHERE v.statut IN ('creance_ouverte', 'partiellement_payee')
               AND c.est_generique = 0
               AND v.dossier_id = ?1
             ORDER BY v.date_vente ASC",
            &parametres![dossier],
            |r| {
                let total: i64 = r.get::<i64>(8)?;
                let paye: i64 = r.get::<i64>(9)?;
                let eteint: i64 = r.get::<i64>(12)?;
                let date_vente: String = r.get::<String>(1)?;
                Ok(serde_json::json!({
                    "vente_id":       r.get::<String>(0)?,
                    "jours_retard":   crate::utils::jours_depuis(&date_vente),
                    "date_vente":     date_vente,
                    "statut":         r.get::<String>(2)?,
                    "client_id":      r.get::<String>(3)?,
                    "client_nom":     r.get::<String>(4)?,
                    "client_code":    r.get::<String>(5)?,
                    "telephone":      r.get::<Option<String>>(6)?,
                    "facture_num":    r.get::<Option<String>>(7)?,
                    "total":          total,
                    // Voir la version fenetre : `total_paye` fait le reste,
                    // `encaisse` dit l'argent verse, `eteint_par_retour` la
                    // part de la dette que les retours ont eteinte.
                    "total_paye":     paye,
                    "encaisse":       crate::coeur::calcul::encaisse(paye, eteint),
                    "eteint_par_retour": eteint,
                    "reste":          crate::coeur::calcul::reste_exigible(total, paye),
                    "nb_relances":    r.get::<i64>(10)?,
                    "derniere_relance": r.get::<Option<String>>(11)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    // Un residu (D41) ne se relance pas.
    lignes.retain(|l| l["reste"] != 0);
    if en_retard_seulement == Some(true) {
        lignes.retain(|l| l["jours_retard"].as_i64().unwrap_or(0) > 30);
    }
    // Les plus en retard d'abord, puis les plus gros montants.
    lignes.sort_by(|a, b| {
        b["jours_retard"].as_i64().cmp(&a["jours_retard"].as_i64())
            .then(b["total"].as_i64().cmp(&a["total"].as_i64()))
    });
    Ok(lignes)
}

pub fn enregistrer_relance_sur_base(
    base: &mut Base,
    vente_id: String,
    canal: String,
    note: Option<String>,
) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let auteur = crate::argent::id_utilisateur_courant_sur(base);
    let now = maintenant_iso();
    base.executer(
        "INSERT INTO relance_creance
         (id, vente_id, canal, note, auteur_id, date_relance, cree_le, origine, dossier_id)
         VALUES (?1,?2,?3,CAST(?4 AS TEXT),?5,?6,?6,'app',?7)",
        &parametres![uuid::Uuid::new_v4().to_string(), vente_id, canal, note, auteur, now, dossier],
    )
    .map_err(|e| e.0)?;
    Ok(())
}

pub fn lire_historique_relances_sur_base(
    base: &mut Base,
    vente_id: String,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT rc.id, rc.canal, rc.note, rc.date_relance, u.nom
         FROM relance_creance rc
         LEFT JOIN utilisateur u ON u.id = rc.auteur_id
         WHERE rc.vente_id = ?1 AND rc.dossier_id = ?2
         ORDER BY rc.date_relance DESC",
        &parametres![vente_id, dossier],
        |r| {
            Ok(serde_json::json!({
                "id":           r.get::<String>(0)?,
                "canal":        r.get::<String>(1)?,
                "note":         r.get::<Option<String>>(2)?,
                "date_relance": r.get::<String>(3)?,
                "auteur_nom":   r.get::<Option<String>>(4)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

pub fn lire_stats_relances_sur_base(base: &mut Base) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let mut compte = |sql: &str, params: &[crate::base::Valeur]| -> Result<i64, String> {
        Ok(base.lire_une(sql, params, |r| r.get::<i64>(0)).map_err(|e| e.0)?.unwrap_or(0))
    };
    let sans_relance = compte(
        "SELECT COUNT(*) FROM vente v
         WHERE v.statut IN ('creance_ouverte','partiellement_payee') AND v.dossier_id = ?1
           AND NOT EXISTS (SELECT 1 FROM relance_creance rc WHERE rc.vente_id = v.id)",
        &parametres![dossier.clone()],
    )?;
    let il_y_a_sept_jours = (chrono::Local::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();
    let relances_semaine = compte(
        "SELECT COUNT(*) FROM relance_creance
         WHERE SUBSTR(date_relance, 1, 10) >= ?1 AND dossier_id = ?2",
        &parametres![il_y_a_sept_jours, dossier.clone()],
    )?;
    // Les creances de l'etat des creances (I4).
    let creances = crate::creances::ouvertes_sur(base)?;
    Ok(serde_json::json!({
        "total_creances":   creances.len(),
        "sans_relance":     sans_relance,
        "relances_semaine": relances_semaine,
        "montant_en_jeu":   creances.iter().map(|c| c.reste).sum::<i64>(),
    }))
}
