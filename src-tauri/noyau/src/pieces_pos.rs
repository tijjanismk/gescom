//! Création automatique de facture depuis le POS.
//! Appelé juste après creer_vente pour lier vente ↔ pièce commerciale.

use crate::utils::maintenant_iso;

/// Crée automatiquement une pièce commerciale "facture" liée à une vente POS.
/// - Comptant  → statut "validee" (non modifiable)
/// - Crédit    → statut "emis"    (modifiable jusqu'au règlement)
pub fn creer_facture_depuis_vente(
    conn: &rusqlite::Connection,
    vente_id: String,
    client_id: String,
    mode_reglement: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    creer_facture_depuis_vente_sur(
        &conn, vente_id, client_id, mode_reglement, utilisateur_role,
    )
}

/// Logique de `creer_facture_depuis_vente`, sur une connexion quelconque.
///
/// Separee de la commande pour etre jouable sur une base de test :
/// les scenarios de `tests_multi_depot` verifient ce que le SQL fait
/// reellement a la base, ce qu'aucun test de formule ne montre.
// Le corps a demenage dans `noyau::argent` : la facture POS est
// une ecriture d'argent, le serveur v2 doit pouvoir la produire.
pub(crate) use crate::argent::creer_facture_depuis_vente_sur;

/// Modifier une facture POS en statut "emis" (crédit non encore réglé).
/// Interdit si statut = "validee".
pub fn modifier_facture_pos(
    conn: &rusqlite::Connection,
    piece_id: String,
    note: Option<String>,
    date_echeance: Option<String>,
) -> Result<(), String> {

    // Exception assumee a l'immuabilite de coeur::pieces.
    //
    // Une facture emise est normalement figee. On tolere ici la retouche
    // de la NOTE et de la DATE D'ECHEANCE sur une facture credit non
    // encore validee : ces deux champs ne portent ni montant, ni TVA,
    // ni article. Ils n'ont donc aucun effet comptable.
    //
    // Toute modification touchant les lignes ou les montants doit passer
    // par modifier_piece, qui applique la regle complete.
    let statut: String = conn.query_row(
        "SELECT statut FROM piece_commerciale WHERE id = ?1",
        rusqlite::params![piece_id],
        |r| r.get(0),
    ).map_err(|_| "Facture introuvable".to_string())?;

    if matches!(statut.as_str(), "validee" | "paye" | "annule" | "transfere") {
        return Err(format!(
            "Facture en statut '{}' — non modifiable. Émettre un avoir.",
            statut
        ));
    }

    conn.execute(
        "UPDATE piece_commerciale
         SET note = ?1, date_echeance = ?2, modifie_le = ?3
         WHERE id = ?4",
        rusqlite::params![note, date_echeance, maintenant_iso(), piece_id],
    ).map_err(|e| e.to_string())?;

    Ok(())
}

/// Valider manuellement une facture crédit → devient "validee".
pub fn valider_facture_credit(
    conn: &rusqlite::Connection,
    piece_id: String,
) -> Result<(), String> {

    let (genre, statut, a_une_vente): (String, String, bool) = conn.query_row(
        "SELECT type_piece, statut, EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = p.id)
         FROM piece_commerciale p WHERE p.id = ?1",
        rusqlite::params![piece_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).map_err(|_| "Facture introuvable".to_string())?;
    crate::coeur::pieces::peut_figer(&genre, &statut, a_une_vente)?;

    conn.execute(
        "UPDATE piece_commerciale
         SET statut = 'validee', modifie_le = ?1 WHERE id = ?2",
        rusqlite::params![maintenant_iso(), piece_id],
    ).map_err(|e| e.to_string())?;

    Ok(())
}

// =====================================================================
//  SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================

use crate::base::Base;
use crate::parametres;

fn statut_sur(base: &mut Base, piece_id: &str) -> Result<String, String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        "SELECT statut FROM piece_commerciale WHERE id = ?1 AND dossier_id = ?2",
        &parametres![piece_id, dossier],
        |r| r.get::<String>(0),
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Facture introuvable".to_string())
}

/// Exception assumee a l'immuabilite : note et echeance seulement,
/// sans effet comptable (voir `modifier_facture_pos`).
pub fn modifier_facture_pos_sur_base(
    base: &mut Base,
    piece_id: String,
    note: Option<String>,
    date_echeance: Option<String>,
) -> Result<(), String> {
    let statut = statut_sur(base, &piece_id)?;
    if matches!(statut.as_str(), "validee" | "paye" | "annule" | "transfere") {
        return Err(format!("Facture en statut '{}' — non modifiable. Émettre un avoir.", statut));
    }
    let dossier = base.dossier().to_string();
    base.executer(
        "UPDATE piece_commerciale
         SET note = CAST(?1 AS TEXT), date_echeance = CAST(?2 AS TEXT), modifie_le = ?3
         WHERE id = ?4 AND dossier_id = ?5",
        &parametres![note, date_echeance, maintenant_iso(), piece_id, dossier],
    )
    .map_err(|e| e.0)?;
    Ok(())
}

pub fn valider_facture_credit_sur_base(base: &mut Base, piece_id: String) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let (genre, statut, a_une_vente): (String, String, bool) = base
        .lire_une(
            "SELECT type_piece, statut,
                    EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = p.id AND v.dossier_id = p.dossier_id)
             FROM piece_commerciale p WHERE p.id = ?1 AND p.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<bool>(2)?)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Facture introuvable".to_string())?;
    crate::coeur::pieces::peut_figer(&genre, &statut, a_une_vente)?;
    base.executer(
        "UPDATE piece_commerciale SET statut = 'validee', modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
        &parametres![maintenant_iso(), piece_id, dossier],
    )
    .map_err(|e| e.0)?;
    Ok(())
}
