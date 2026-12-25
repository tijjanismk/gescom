//! L'unite de vente RELUE en base (revue du 20/11/2026, C2, A10, B10).
//!
//! Le poste envoie le facteur et le prix de reference avec chaque ligne.
//! Rien n'obligeait a les croire : un prix de reference baisse cachait la
//! remise du plafond et de l'Historique, un facteur faux sortait un kilo
//! au lieu d'un sac. Le serveur les relit ; ce que le poste envoie ne sert
//! plus qu'a l'afficher.

use crate::argent::ParamsLigneInput;
use crate::base::Acces;
use crate::coeur::plafonds::reference_ttc;
use crate::coeur::tva::{exiger_sans_tva, taux_applique, VIDER_LE_PANIER};
use crate::parametres;

const INCONNUE: &str = "Cette unité n'est pas celle de l'article : recharger l'écran.";

const LIRE: &str = "SELECT u.facteur, u.prix_reference, COALESCE(a.taux_tva_defaut, 0.0)
     FROM unite_vente u JOIN article a ON a.id = u.article_id
     WHERE u.id = ?1 AND u.article_id = ?2";

/// Ce que la base dit d'une unite : son facteur, son prix de reference TTC.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unite {
    pub facteur: f64,
    pub reference_ttc: i64,
}

/// Le prix de reference au taux qui s'applique : sans TVA quand la
/// boutique l'a coupee (D68), sinon sa coupure passerait pour une remise.
fn unite((facteur, prix, taux): (f64, i64, f64), boutique: Option<i64>) -> Unite {
    Unite { facteur, reference_ttc: reference_ttc(prix, taux_applique(boutique, taux)) }
}

pub fn lire(conn: &rusqlite::Connection, article_id: &str, unite_vente_id: &str) -> Result<Unite, String> {
    let boutique = crate::assistant::tva_boutique(conn);
    conn.query_row(LIRE, rusqlite::params![unite_vente_id, article_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map(|u| unite(u, boutique))
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => INCONNUE.to_string(),
            autre => autre.to_string(),
        })
}

pub fn lire_sur(acces: &mut impl Acces, article_id: &str, unite_vente_id: &str) -> Result<Unite, String> {
    let boutique = crate::assistant::tva_boutique_sur(acces);
    acces
        .lire_une(LIRE, &parametres![unite_vente_id, article_id], |r| {
            Ok((r.get::<f64>(0)?, r.get::<i64>(1)?, r.get::<f64>(2)?))
        })
        .map_err(|e| e.0)?
        .map(|u| unite(u, boutique))
        .ok_or_else(|| INCONNUE.to_string())
}

/// Les lignes d'une vente, facteur et prix de reference relus.
pub fn relire_vente(conn: &rusqlite::Connection, lignes: &mut [ParamsLigneInput]) -> Result<(), String> {
    let boutique = crate::assistant::tva_boutique(conn);
    for l in lignes {
        exiger_sans_tva(boutique, l.taux_tva.unwrap_or(0.0), VIDER_LE_PANIER)?;
        let u = lire(conn, &l.article_id, &l.unite_vente_id)?;
        l.facteur = u.facteur;
        l.prix_reference = u.reference_ttc;
    }
    Ok(())
}

pub fn relire_vente_sur(acces: &mut impl Acces, lignes: &mut [ParamsLigneInput]) -> Result<(), String> {
    let boutique = crate::assistant::tva_boutique_sur(acces);
    for l in lignes {
        exiger_sans_tva(boutique, l.taux_tva.unwrap_or(0.0), VIDER_LE_PANIER)?;
        let u = lire_sur(acces, &l.article_id, &l.unite_vente_id)?;
        l.facteur = u.facteur;
        l.prix_reference = u.reference_ttc;
    }
    Ok(())
}
