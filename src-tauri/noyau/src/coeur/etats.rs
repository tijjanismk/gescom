//! Ce qui peut changer de statut, et vers quoi : le cheque, la session de
//! caisse, la vente (revue du 20/11/2026, cause 3). Les pieces ont leurs
//! regles dans `coeur::pieces`.
//!
//! Le defaut commun : on ecrivait le statut d'arrivee sans regarder celui
//! de depart. Un cheque se rejetait deux fois, une caisse fermee se
//! refermait, une vente annulee revenait dans les creances. Ici, tout ce
//! qui n'est pas permis est refuse, et le refus dit quoi faire.
//!
//! Regles pures, appelees par les DEUX versions de chaque commande.

/// Le cycle d'un cheque : recu → depose → encaisse ou rejete. Un depot se
/// defait (on l'a coche trop tot). Encaisse et rejete sont la fin.
pub fn changer_cheque(de: &str, vers: &str) -> Result<(), String> {
    if !matches!(vers, "recu" | "depose" | "encaisse" | "rejete") {
        return Err(format!("Statut inconnu : {vers}"));
    }
    match (de, vers) {
        ("encaisse", _) => Err("Ce chèque est encaissé : l'argent est sur le compte. \
                                Pour le corriger, saisir un mouvement de caisse."
            .to_string()),
        // Le rejet a contre-passe le paiement : le refaire compterait la
        // dette deux fois.
        ("rejete", _) => Err("Ce chèque est déjà rejeté : la créance du client est rouverte. \
                              S'il paie à nouveau, enregistrer un nouveau règlement."
            .to_string()),
        (a, b) if a == b => Err("Ce chèque est déjà dans cet état.".to_string()),
        _ => Ok(()),
    }
}

/// Fermer une caisse, une seule fois : la refermer reecrivait l'ecart du
/// soir, sans trace.
pub fn fermer_caisse(statut: &str) -> Result<(), String> {
    if statut != "ouverte" {
        return Err("Cette caisse est déjà fermée : son écart ne se réécrit pas.".to_string());
    }
    Ok(())
}

/// Le fond qu'on met dans le tiroir : zero, ou de l'argent.
pub fn verifier_fond(fond: i64) -> Result<(), String> {
    if fond < 0 {
        return Err("Le fond de caisse ne peut pas être négatif.".to_string());
    }
    Ok(())
}

/// Annuler un reglement : pas sur une vente annulee. L'annulation a deja
/// rendu l'argent ; recommencer le sortait une seconde fois et rouvrait la
/// vente en creance.
pub fn annuler_reglement(statut_vente: &str) -> Result<(), String> {
    if statut_vente == "annulee" {
        return Err("Cette vente est annulée : ses règlements ont été traités avec elle, \
                    ils ne s'annulent plus un par un."
            .to_string());
    }
    Ok(())
}

/// Passer en irrecouvrable : seulement une creance.
pub fn marquer_irrecouvrable(statut_vente: &str) -> Result<(), String> {
    match statut_vente {
        "creance_ouverte" | "partiellement_payee" => Ok(()),
        "payee" => Err("Cette vente est déjà entièrement payée".to_string()),
        "irrecouvrable" => Err("Cette créance est déjà marquée irrécouvrable".to_string()),
        "annulee" => Err("Cette vente est annulée : elle ne doit plus rien.".to_string()),
        autre => Err(format!("Cette vente n'est pas une créance (statut « {autre} »).")),
    }
}

/// Un retour : pas sur une vente annulee (D71). L'annulation a deja remis
/// la marchandise et rendu l'argent ; un retour les rendait une seconde
/// fois et refaisait de la vente une creance ou une vente payee.
pub fn retourner(statut_vente: &str) -> Result<(), String> {
    if statut_vente == "annulee" {
        return Err("Cette vente est annulée : sa marchandise et son argent ont déjà été traités, \
                    il n'y a plus rien à retourner."
            .to_string());
    }
    Ok(())
}

/// Le statut d'une vente dont un retour vient d'eteindre de la dette.
///
/// Une creance sortie des comptes le reste tant qu'il en reste du perdu
/// (D71) : le retour partiel la faisait revenir « partiellement payee »,
/// sa ligne d'irrecouvrable toujours en place. Rien ne reste : `payee`,
/// comme apres un recouvrement.
pub fn statut_apres_retour(actuel: &str, total: i64, paye: i64) -> &'static str {
    if actuel == "irrecouvrable" {
        return super::calcul::statut_apres_recouvrement(total, paye);
    }
    super::calcul::libelle_statut_vente(&super::calcul::statut_vente(total, paye))
}

/// Le statut d'une vente apres un paiement DEFAIT (cheque rejete,
/// reglement annule). `calcule` vient de `calcul::statut_vente`.
///
/// Une vente annulee le reste, une creance sortie des comptes aussi : le
/// recalcul les faisait revenir dans les creances en silence.
pub fn statut_apres_paiement_defait<'a>(actuel: &'a str, calcule: &'a str) -> &'a str {
    match actuel {
        "annulee" | "irrecouvrable" => actuel,
        _ => calcule,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_cheque_n_a_que_deux_fins() {
        for (de, vers) in [("recu", "depose"), ("recu", "encaisse"), ("recu", "rejete"), ("depose", "encaisse"), ("depose", "rejete"), ("depose", "recu")] {
            assert!(changer_cheque(de, vers).is_ok(), "{de} -> {vers}");
        }
        for fin in ["encaisse", "rejete"] {
            for vers in ["recu", "depose", "encaisse", "rejete"] {
                assert!(changer_cheque(fin, vers).is_err(), "{fin} -> {vers}");
            }
        }
        assert!(changer_cheque("depose", "depose").is_err());
        assert!(changer_cheque("rejete", "n_importe").unwrap_err().contains("inconnu"));
    }

    #[test]
    fn une_caisse_se_ferme_une_fois() {
        assert!(fermer_caisse("ouverte").is_ok());
        assert!(fermer_caisse("fermee").is_err());
        assert!(verifier_fond(0).is_ok() && verifier_fond(-1).is_err());
    }

    #[test]
    fn un_retour_ne_ressuscite_pas_une_vente() {
        assert!(retourner("annulee").unwrap_err().contains("annulée"));
        for ouvert in ["payee", "creance_ouverte", "partiellement_payee", "irrecouvrable"] {
            assert!(retourner(ouvert).is_ok(), "{ouvert}");
        }
        assert_eq!(statut_apres_retour("irrecouvrable", 10_000, 4_000), "irrecouvrable");
        assert_eq!(statut_apres_retour("irrecouvrable", 10_000, 10_000), "payee");
        assert_eq!(statut_apres_retour("creance_ouverte", 10_000, 4_000), "partiellement_payee");
        assert_eq!(statut_apres_retour("partiellement_payee", 10_000, 10_000), "payee");
    }

    #[test]
    fn une_vente_close_le_reste() {
        for clos in ["annulee", "irrecouvrable"] {
            assert_eq!(statut_apres_paiement_defait(clos, "creance_ouverte"), clos);
        }
        assert_eq!(statut_apres_paiement_defait("payee", "creance_ouverte"), "creance_ouverte");
        assert!(annuler_reglement("annulee").is_err() && annuler_reglement("payee").is_ok());
        for refuse in ["payee", "annulee", "irrecouvrable", "autre"] {
            assert!(marquer_irrecouvrable(refuse).is_err(), "{refuse}");
        }
        assert!(marquer_irrecouvrable("partiellement_payee").is_ok());
    }
}
