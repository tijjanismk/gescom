//! Gescom simplifie (D72, propose) : ce que cette edition ne fait pas.
//!
//! Un reglage PAR DOSSIER, et un seul code : le simplifie vise la petite
//! boutique, le complet reste ce qu'il est. Partent : devis, proforma,
//! commande, bons de livraison et de reception, TVA, avoirs clients — un
//! retour se rembourse. Regle pure ; `noyau::edition` la lit en base, le
//! serveur la fait respecter (cacher un bouton ne suffit pas).
//!
//! A ne pas confondre avec « Boutique simple » (`coeur::menu`, D37), qui
//! ne change que l'affichage du menu et cache des ecrans gardes ici.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Edition {
    /// Tout Gescom. Un dossier sans reglage est complet : aucune base
    /// d'avant ne change.
    #[default]
    Complet,
    Simplifie,
}

impl Edition {
    /// Le mot garde en base. Un mot inconnu est une erreur, pas le
    /// complet : on n'ouvre pas une boutique sur un doute.
    pub fn lire(mot: Option<&str>) -> Result<Edition, String> {
        match mot.map(str::trim) {
            None | Some("") | Some("complet") => Ok(Edition::Complet),
            Some("simplifie") => Ok(Edition::Simplifie),
            Some(autre) => Err(format!("Édition de Gescom inconnue : « {autre} ».")),
        }
    }

    pub fn mot(self) -> &'static str {
        match self {
            Edition::Complet => "complet",
            Edition::Simplifie => "simplifie",
        }
    }

    pub fn simplifie(self) -> bool {
        self == Edition::Simplifie
    }
}

const PIECES: &str = "Les devis, proformas, commandes et bons de livraison";
const AVOIRS: &str = "Les avoirs clients";
const TVA: &str = "La TVA";

/// Les commandes que le serveur refuse a un dossier simplifie, et ce
/// qu'elles servent. Celles qui restent mais dont une VALEUR est refusee
/// (un retour en avoir, une vente payee par avoir) se jugent dans leur
/// module, par `exiger_sans_avoir`.
pub const RETIREES: &[(&str, &str)] = &[
    ("creer_piece", PIECES),
    ("creer_piece_fournisseur", PIECES),
    ("dupliquer_piece", PIECES),
    ("convertir_piece", PIECES),
    ("convertir_commande_en_livraison_et_facture", PIECES),
    ("changer_statut_piece", PIECES),
    ("valider_facture", PIECES),
    ("valider_facture_credit", PIECES),
    ("valider_facture_fournisseur", PIECES),
    ("enregistrer_livraison", PIECES),
    ("sauvegarder_config_suivi_livraison", PIECES),
    ("accorder_avoir_client", AVOIRS),
    ("appliquer_avoir_vente", AVOIRS),
    ("reactiver_avoir", AVOIRS),
    ("sauvegarder_config_avoirs", AVOIRS),
    ("annuler_facture_par_avoir", AVOIRS),
    ("definir_tva_boutique", TVA),
    ("sauvegarder_tva_article", TVA),
];

pub fn est_retiree(commande: &str) -> bool {
    RETIREES.iter().any(|(c, _)| *c == commande)
}

/// Le refus d'une commande retiree. `None` : elle passe.
pub fn refus(edition: Edition, commande: &str) -> Option<String> {
    if !edition.simplifie() {
        return None;
    }
    RETIREES
        .iter()
        .find(|(c, _)| *c == commande)
        .map(|(_, quoi)| format!("{quoi} n'existent pas dans Gescom simplifié.").replace("TVA n'existent", "TVA n'existe"))
}

/// Aucun avoir client ne nait ni ne se consomme : l'argent d'un retour
/// se rend, il ne se garde pas.
pub fn exiger_sans_avoir(edition: Edition) -> Result<(), String> {
    if edition.simplifie() {
        return Err("Pas d'avoir client dans Gescom simplifié : un retour se rembourse.".to_string());
    }
    Ok(())
}

/// Le mode d'un retour et celui du reliquat d'un echange, juges. En
/// simplifie, un reliquat sans mode se rembourse ; en complet, il part en
/// avoir comme avant — rien ne change.
pub fn mode_du_reliquat(edition: Edition, mode_retour: &str, reliquat: Option<String>) -> Result<Option<String>, String> {
    if !edition.simplifie() {
        return Ok(reliquat);
    }
    if mode_retour == "avoir_conserve" || !matches!(reliquat.as_deref(), None | Some("remboursement")) {
        exiger_sans_avoir(edition)?;
    }
    Ok(Some("remboursement".to_string()))
}

/// « On rend le chèque » (le proprietaire, 26/12/2026) : ce qui a ete paye
/// par un cheque que la banque n'a pas encore paye ne sort pas en billets.
/// `rembourse` : tout ce que les retours de la vente ont sorti, celui-ci
/// compris ; `en_attente` : ses cheques ni encaisses ni rejetes.
pub fn exiger_argent_encaisse(edition: Edition, verse: i64, rembourse: i64, en_attente: i64) -> Result<(), String> {
    if !edition.simplifie() || en_attente == 0 || rembourse <= (verse - en_attente).max(0) {
        return Ok(());
    }
    Err("CHEQUE_NON_ENCAISSE : cette vente a été payée par un chèque que la banque n'a pas encore payé. \
         Tout est rapporté : rendre le chèque au client. Une partie seulement : attendre que le chèque \
         soit « Encaissé » (écran Chèques), ou faire un échange."
        .to_string())
}

pub fn cheque_a_la_banque(numero: &str) -> String {
    format!(
        "Le chèque n° {numero} est déjà déposé à la banque : il ne peut plus être rendu. \
         Attendre sa réponse, puis le marquer « Encaissé » ou « Rejeté » dans l'écran Chèques."
    )
}

/// Un reglement par cheque dont la fiche manque : rien ne dit ou il est.
pub fn cheque_sans_fiche() -> String {
    "Cette vente a été payée par un chèque sans numéro dans Gescom. Le compléter dans l'écran \
     Chèques (« À compléter »). Si la banque l'a payé, le marquer « Encaissé ». Puis \
     recommencer le retour."
        .to_string()
}

/// Un cheque qui paie deux factures ne se rend pas pour une seule.
pub fn cheque_partage(numero: &str) -> String {
    format!(
        "Le chèque n° {numero} paie aussi une autre facture : il ne se rend pas au client. \
         Attendre qu'il soit « Encaissé » (écran Chèques), puis rembourser."
    )
}

/// La reponse a « la boutique facture-t-elle la TVA ? » telle qu'elle
/// s'applique : toujours « Non » en simplifie. La vraie reponse reste en
/// base, pour le jour ou le dossier passe au complet.
pub fn tva_appliquee(edition: Edition, repondue: Option<i64>) -> Option<i64> {
    if edition.simplifie() { Some(0) } else { repondue }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sans_reglage_le_dossier_est_complet() {
        assert_eq!(Edition::lire(None), Ok(Edition::Complet));
        for e in [Edition::Complet, Edition::Simplifie] {
            assert_eq!(Edition::lire(Some(e.mot())), Ok(e));
        }
        assert!(Edition::lire(Some("gratuit")).unwrap_err().contains("inconnue"));
    }

    #[test]
    fn le_complet_ne_refuse_rien() {
        for (c, _) in RETIREES {
            assert_eq!(refus(Edition::Complet, c), None, "{c}");
            assert!(refus(Edition::Simplifie, c).unwrap().contains("simplifié"), "{c}");
        }
        assert!(exiger_sans_avoir(Edition::Complet).is_ok());
        for r in [None, Some("avoir".to_string()), Some("remboursement".to_string())] {
            assert_eq!(mode_du_reliquat(Edition::Complet, "avoir_conserve", r.clone()), Ok(r));
        }
        assert_eq!(tva_appliquee(Edition::Complet, None), None);
        assert_eq!(tva_appliquee(Edition::Complet, Some(18)), Some(18));
        assert_eq!(refus(Edition::Simplifie, "definir_tva_boutique").unwrap(), "La TVA n'existe pas dans Gescom simplifié.");
    }

    #[test]
    fn ce_que_la_boutique_garde_passe() {
        for c in [
            "creer_vente", "creer_facture_depuis_vente", "enregistrer_retour_groupe", "enregistrer_achat",
            "annuler_facture_fournisseur_par_avoir", "enregistrer_retour_fournisseur", "definir_reference_piece",
            "regler_creance", "enregistrer_paiement", "noter_impression", "modifier_piece", "definir_reglages_dossier",
            "rembourser_avoir",
        ] {
            assert_eq!(refus(Edition::Simplifie, c), None, "{c}");
        }
    }

    #[test]
    fn un_cheque_en_attente_ne_sort_pas_en_billets() {
        let s = Edition::Simplifie;
        assert!(exiger_argent_encaisse(s, 100_000, 100_000, 100_000).unwrap_err().contains("CHEQUE_NON_ENCAISSE"));
        assert!(exiger_argent_encaisse(s, 100_000, 1, 100_000).is_err());
        // Moitie especes : les especes sortent, pas plus.
        assert!(exiger_argent_encaisse(s, 100_000, 50_000, 50_000).is_ok());
        assert!(exiger_argent_encaisse(s, 100_000, 50_001, 50_000).is_err());
        assert!(exiger_argent_encaisse(s, 100_000, 100_000, 0).is_ok());
        assert!(exiger_argent_encaisse(Edition::Complet, 100_000, 100_000, 100_000).is_ok());
    }

    #[test]
    fn un_retour_ne_peut_que_rembourser() {
        let s = Edition::Simplifie;
        assert!(mode_du_reliquat(s, "avoir_conserve", None).is_err());
        assert!(mode_du_reliquat(s, "echange", Some("avoir".into())).is_err());
        for mode in ["remboursement", "echange"] {
            assert_eq!(mode_du_reliquat(s, mode, None), Ok(Some("remboursement".into())));
        }
        assert_eq!(tva_appliquee(s, Some(18)), Some(0));
    }
}
