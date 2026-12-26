//! Création automatique de facture depuis le POS.
//! Appelé juste après creer_vente pour lier vente ↔ pièce commerciale.
//! L'écriture elle-même est dans `argent::creer_facture_depuis_vente_sur_base`.

use crate::utils::maintenant_iso;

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

/// Modifier une facture POS en statut "emis" (crédit non encore réglé).
/// Interdit si statut = "validee".
///
/// Exception assumee a l'immuabilite : note et echeance seulement, sans
/// effet comptable.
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

/// Valider manuellement une facture crédit → devient "validee".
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
