//! Chèques reçus — suivi de l'encaissement.
//!
//! Un paiement par chèque n'est pas de l'argent : c'est une promesse.
//! Le commerçant doit savoir lesquels sont déposés, encaissés, rejetés,
//! et lesquels dorment dans un tiroir depuis trois semaines.
//!
//! Le chèque N'ENTRE PAS dans le rapprochement de caisse — comme le
//! mobile money, il n'est pas dans le tiroir (cf. D29). Il figure
//! seulement dans les totaux par moyen.
//!
//! Cycle :
//!   recu -> depose -> encaisse
//!               \\-> rejete  (le paiement est annulé, la créance rouvre)

use crate::utils::maintenant_iso;

// `cheque_recu` n'est pas cloisonnee ; `vente`, `paiement`, `journal`
// le sont. L'age d'un cheque se calcule en Rust (`utils::jours_depuis`)
// : `julianday` n'existe pas sur PostgreSQL.

use crate::base::{Acces, Base};
use crate::parametres;

/// Enregistre un chèque, rattaché au paiement qui l'a créé.
#[allow(clippy::too_many_arguments)]
pub fn enregistrer_cheque_sur_base(
    base: &mut Base,
    paiement_id: Option<String>,
    vente_id: Option<String>,
    numero: String,
    banque: String,
    tireur: Option<String>,
    montant: i64,
    date_emission: Option<String>,
    date_echeance: Option<String>,
) -> Result<String, String> {
    if numero.trim().is_empty() {
        return Err("Le numéro du chèque est obligatoire".to_string());
    }
    if banque.trim().is_empty() {
        return Err("La banque est obligatoire".to_string());
    }
    if montant <= 0 {
        return Err("Le montant doit être positif".to_string());
    }
    let now = maintenant_iso();
    let id = uuid::Uuid::new_v4().to_string();

    let doublon: Option<String> = base
        .lire_une(
            "SELECT id FROM cheque_recu
             WHERE numero = ?1 AND banque = ?2 AND statut <> 'rejete'",
            &parametres![numero.trim(), banque.trim()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?;
    if doublon.is_some() {
        return Err(format!(
            "Le chèque n° {} de {} est déjà enregistré.",
            numero.trim(),
            banque.trim()
        ));
    }

    // L'ecran de vente n'envoie que la vente (D71).
    let paiement_id = match (&paiement_id, &vente_id) {
        (None, Some(v)) => paiement_par_cheque_sur(base, v, montant, false)?,
        _ => paiement_id,
    };

    base.executer(
        "INSERT INTO cheque_recu
         (id, paiement_id, vente_id, numero, banque, tireur, montant,
          date_emission, date_echeance, statut, cree_le, modifie_le, origine)
         VALUES (?1,CAST(?2 AS TEXT),CAST(?3 AS TEXT),?4,?5,CAST(?6 AS TEXT),?7,
                 CAST(?8 AS TEXT),CAST(?9 AS TEXT),'recu',?10,?10,'app')",
        &parametres![
            id.clone(), paiement_id, vente_id, numero.trim(), banque.trim(),
            tireur, montant, date_emission, date_echeance, now
        ],
    )
    .map_err(|e| e.0)?;
    Ok(id)
}

/// Le paiement que ce chèque a fait sur cette vente : en mode chèque, du
/// même montant, ni annulé, ni déjà celui d'un autre chèque. `None` : la
/// vente n'a pas été payée par lui.
///
/// Sans ce lien, un chèque rejeté laissait la vente « payée » : la dette du
/// client disparaissait, alors que l'écran promettait qu'elle se rouvre.
///
/// `avec_la_vente` : seulement le paiement écrit EN MÊME TEMPS que la
/// vente. Pour un chèque d'avant D71, le seul qu'il ait pu faire : un
/// règlement par chèque venu ensuite est celui d'un autre chèque.
fn paiement_par_cheque_sur(
    acces: &mut impl Acces,
    vente_id: &str,
    montant: i64,
    avec_la_vente: bool,
) -> Result<Option<String>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT p.id FROM paiement p
             WHERE p.vente_id = ?1 AND p.dossier_id = ?2 AND p.mode = 'cheque' AND p.montant = ?3
               AND NOT EXISTS (SELECT 1 FROM paiement a WHERE a.annule_paiement_id = p.id AND a.dossier_id = ?2)
               AND NOT EXISTS (SELECT 1 FROM cheque_recu ch WHERE ch.paiement_id = p.id)
               AND (CAST(?4 AS BIGINT) = 0
                    OR p.cree_le = (SELECT v.cree_le FROM vente v WHERE v.id = ?1 AND v.dossier_id = ?2))
             ORDER BY p.cree_le, p.id LIMIT 1",
            &parametres![vente_id, dossier, montant, i64::from(avec_la_vente)],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)
}

/// Chèques, filtrables par statut.
pub fn lire_cheques_sur_base(base: &mut Base, statut: Option<String>) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let dep: Option<String> = match statut {
        Some(s) if !s.is_empty() && s != "tous" => Some(s),
        _ => None,
    };

    let cheques: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT ch.id, ch.numero, ch.banque, COALESCE(ch.tireur,''),
                    ch.montant, ch.date_emission, ch.date_echeance, ch.statut,
                    ch.cree_le, COALESCE(c.nom, '—')
             FROM cheque_recu ch
             LEFT JOIN vente v ON v.id = ch.vente_id AND v.dossier_id = ?2
             LEFT JOIN client c ON c.id = v.client_id
             WHERE (CAST(?1 AS TEXT) IS NULL OR ch.statut = ?1)
             ORDER BY
               CASE ch.statut WHEN 'recu' THEN 0 WHEN 'depose' THEN 1 ELSE 2 END,
               COALESCE(ch.date_echeance, ch.cree_le)",
            &parametres![dep, dossier],
            |r| {
                let cree_le: String = r.get::<String>(8)?;
                Ok(serde_json::json!({
                    "id":            r.get::<String>(0)?,
                    "numero":        r.get::<String>(1)?,
                    "banque":        r.get::<String>(2)?,
                    "tireur":        r.get::<String>(3)?,
                    "montant":       r.get::<i64>(4)?,
                    "date_emission": r.get::<Option<String>>(5)?,
                    "date_echeance": r.get::<Option<String>>(6)?,
                    "statut":        r.get::<String>(7)?,
                    "jours_detention": crate::utils::jours_depuis(&cree_le),
                    "cree_le":       cree_le,
                    "client":        r.get::<String>(9)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    let en_attente: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant),0) AS BIGINT) FROM cheque_recu
             WHERE statut IN ('recu','depose')",
            &[],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    // Un cheque garde plus de 15 jours perd sa valeur de recours.
    let nb_dormants = cheques
        .iter()
        .filter(|c| c["statut"] == "recu" && c["jours_detention"].as_i64().unwrap_or(0) > 15)
        .count();

    Ok(serde_json::json!({
        "cheques": cheques,
        "total_en_attente": en_attente,
        "nb_dormants": nb_dormants,
    }))
}

/// Fait avancer un chèque dans son cycle.
///
/// Un rejet ANNULE le paiement : la créance du client se rouvre. C'est
/// le seul cas où de l'argent déjà compté disparaît.
pub fn changer_statut_cheque_sur_base(
    base: &mut Base,
    cheque_id: String,
    statut: String,
    motif: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let now = maintenant_iso();

    let (ancien, paiement_id, vente_id, montant): (String, Option<String>, Option<String>, i64) = base
        .lire_une(
            "SELECT statut, paiement_id, vente_id, montant FROM cheque_recu WHERE id = ?1",
            &parametres![cheque_id.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<Option<String>>(1)?, r.get::<Option<String>>(2)?, r.get::<i64>(3)?)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Chèque introuvable".to_string())?;

    crate::coeur::etats::changer_cheque(&ancien, &statut)?;
    // Un cheque enregistre avant D71 n'a pas son paiement : on le retrouve.
    let paiement_id = match (&paiement_id, &vente_id) {
        (None, Some(v)) if statut == "rejete" => paiement_par_cheque_sur(base, v, montant, true)?,
        _ => paiement_id,
    };
    // Reglement deja annule a la main : voir la version Connection.
    let deja_defait = match &paiement_id {
        Some(p) => {
            base.lire_une(
                "SELECT COUNT(*) FROM paiement WHERE annule_paiement_id = ?1 AND dossier_id = ?2",
                &parametres![p.clone(), dossier.clone()],
                |r| r.get::<i64>(0),
            )
            .map_err(|e| e.0)?
            .unwrap_or(0)
                > 0
        }
        None => false,
    };
    let paiement_id = paiement_id.filter(|_| !deja_defait);

    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "UPDATE cheque_recu SET statut = ?1, motif_rejet = CAST(?2 AS TEXT), modifie_le = ?3 WHERE id = ?4",
        &parametres![statut.clone(), motif.clone(), now.clone(), cheque_id.clone()],
    )
    .map_err(|e| e.0)?;

    let mut creance_rouverte = false;
    if statut == "rejete" {
        // Contre-passation, pas suppression — voir la version Connection.
        let auteur = crate::argent::id_utilisateur_courant_sur(&mut tx);
        if let (Some(pid), Some(vid)) = (&paiement_id, &vente_id) {
            tx.executer(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement, auteur_id,
                  cree_le, cree_par, origine, annule_paiement_id, dossier_id)
                 VALUES (?1, ?2, ?3, 'cheque', ?4, ?5, ?4, ?5, 'rejet_cheque', ?6, ?7)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(), vid.clone(), -montant, now.clone(),
                    auteur.clone(), pid.clone(), dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;

            let ouverte: Option<String> = tx
                .lire_une(
                    "SELECT id FROM session_caisse WHERE statut = 'ouverte' AND dossier_id = ?1 LIMIT 1",
                    &parametres![dossier.clone()],
                    |r| r.get::<String>(0),
                )
                .ok()
                .flatten();
            let session = match ouverte {
                Some(s) => Some(s),
                None => tx
                    .lire_une(
                        "SELECT session_id FROM mouvement_caisse
                         WHERE operation_id = ?1 AND moyen = 'cheque' AND sens = 'entree' AND dossier_id = ?2
                         ORDER BY cree_le DESC LIMIT 1",
                        &parametres![vid.clone(), dossier.clone()],
                        |r| r.get::<String>(0),
                    )
                    .ok()
                    .flatten(),
            };
            if let Some(sid) = session {
                tx.executer(
                    "INSERT INTO mouvement_caisse
                     (id, session_id, sens, moyen, montant, motif, libelle,
                      operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                     VALUES (?1,?2,'sortie','cheque',?3,'cheque_rejete',?4,?5,?6,?6,?7,'app',?8)",
                    &parametres![
                        uuid::Uuid::new_v4().to_string(), sid, montant,
                        format!("Chèque rejeté{}", motif.as_deref().map(|m| format!(" — {m}")).unwrap_or_default()),
                        vid.clone(), now.clone(), auteur, dossier.clone()
                    ],
                )
                .map_err(|e| e.0)?;
            }
        }
        if let Some(vid) = &vente_id {
            let total: i64 = tx
                .lire_une(
                    "SELECT CAST(COALESCE(SUM(prix_pratique*quantite),0) AS BIGINT)
                     FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
                    &parametres![vid.clone(), dossier.clone()],
                    |r| r.get::<i64>(0),
                )
                .map_err(|e| e.0)?
                .unwrap_or(0);
            let paye: i64 = tx
                .lire_une(
                    "SELECT CAST(COALESCE(SUM(montant),0) AS BIGINT)
                     FROM paiement WHERE vente_id = ?1 AND dossier_id = ?2",
                    &parametres![vid.clone(), dossier.clone()],
                    |r| r.get::<i64>(0),
                )
                .map_err(|e| e.0)?
                .unwrap_or(0);
            let st = match crate::coeur::calcul::statut_vente(total, paye) {
                crate::coeur::calcul::StatutVente::Payee => "payee",
                crate::coeur::calcul::StatutVente::PartiellementPayee => "partiellement_payee",
                crate::coeur::calcul::StatutVente::CreanceOuverte => "creance_ouverte",
            };
            // Une vente annulee ou sortie des comptes le reste.
            let actuel: String = tx
                .lire_une(
                    "SELECT statut FROM vente WHERE id = ?1 AND dossier_id = ?2",
                    &parametres![vid.clone(), dossier.clone()],
                    |r| r.get::<String>(0),
                )
                .map_err(|e| e.0)?
                .ok_or_else(|| "Vente introuvable".to_string())?;
            let st = crate::coeur::etats::statut_apres_paiement_defait(&actuel, st);
            tx.executer(
                "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
                &parametres![st, now.clone(), vid.clone(), dossier.clone()],
            )
            .map_err(|e| e.0)?;
            // La piece liee redevient 'emis' si la vente n'est plus soldee.
            if st != "payee" {
                let _ = tx.executer(
                    "UPDATE piece_commerciale SET statut = 'emis', modifie_le = ?1
                     WHERE id = (SELECT piece_id FROM vente WHERE id = ?2)
                       AND statut = 'paye' AND dossier_id = ?3",
                    &parametres![now.clone(), vid.clone(), dossier.clone()],
                );
            }
            creance_rouverte = matches!(st, "creance_ouverte" | "partiellement_payee");
        }
    }

    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          ancien_valeur, nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'cheque_statut','cheque_recu',?2,NULL,?3,?4,'app',?5,?6)",
        &parametres![uuid::Uuid::new_v4().to_string(), cheque_id, ancien, statut.clone(), now, dossier],
    );
    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "statut": statut,
        "montant": montant,
        "creance_rouverte": creance_rouverte,
        // Une vente annulee ou perdue ne revient pas en creance, mais son
        // paiement par cheque, lui, est bien defait : l'ecran le dit.
        "paiement_annule": statut == "rejete" && paiement_id.is_some() && vente_id.is_some(),
    }))
}
