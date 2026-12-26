//! D72 (propose) — l'edition d'un dossier : complete ou simplifiee.
//!
//! `config_app`, cle `edition:<dossier>` ; absente, le dossier est
//! complet. Les regles sont dans `coeur::edition`.

use crate::base::Acces;
use crate::coeur::edition::{self as regles, Edition};
use crate::parametres;

fn cle(dossier: &str) -> String {
    format!("edition:{dossier}")
}

/// L'edition du dossier courant. Une lecture en echec est une erreur :
/// qui l'appelle refuse, il ne devine pas.
pub fn lire_sur(acces: &mut impl Acces) -> Result<Edition, String> {
    let dossier = acces.dossier().to_string();
    let mot: Option<String> = acces
        .lire_une("SELECT valeur FROM config_app WHERE cle = ?1", &parametres![cle(&dossier)], |r| r.get::<String>(0))
        .map_err(|e| e.0)?;
    Edition::lire(mot.as_deref())
}

/// Pose l'edition d'un dossier, dans la transaction de l'appelant. A sa
/// creation seulement (l'assistant, un dossier de plus) : un dossier qui a
/// deja des avoirs, des devis ou des bons ouverts devrait d'abord les
/// solder.
pub(crate) fn poser_sur(acces: &mut impl Acces, dossier: &str, edition: Edition) -> Result<(), String> {
    acces
        .executer(
            "INSERT INTO config_app (cle, valeur) VALUES (?1, ?2)
             ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
            &parametres![cle(dossier), edition.mot()],
        )
        .map(|_| ())
        .map_err(|e| e.0)
}

/// Ce que le serveur repond a une commande que ce dossier n'a pas. Le nom
/// se juge d'abord : les autres commandes ne coutent pas une lecture.
pub fn refus_sur(acces: &mut impl Acces, commande: &str) -> Option<String> {
    if !regles::est_retiree(commande) {
        return None;
    }
    match lire_sur(acces) {
        Ok(e) => regles::refus(e, commande),
        Err(e) => Some(format!("L'édition de ce dossier ne se lit pas : {e}")),
    }
}

/// Aucun avoir client dans un dossier simplifie.
pub fn exiger_sans_avoir_sur(acces: &mut impl Acces) -> Result<(), String> {
    regles::exiger_sans_avoir(lire_sur(acces)?)
}
