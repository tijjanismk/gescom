//! Le journal metier, dit en francais (v3, B-1).
//!
//! Le journal s'ecrit partout depuis la v1 (`vente_creee`,
//! `reglement_annule`…) ; il ne se lisait nulle part. Pour le lire, il
//! faut nommer chaque type d'evenement comme le commercant le dirait.
//! Un type inconnu reste lisible : on l'affiche tel quel, souligne.

/// (type, libelle) — l'ordre est celui du filtre a l'ecran.
pub const TYPES: &[(&str, &str)] = &[
    ("vente_creee", "Vente"),
    ("remise_accordee", "Remise accordée"),
    ("creance_reglee", "Règlement client"),
    ("reglement_annule", "Règlement annulé"),
    ("recouvrement_exceptionnel", "Recouvrement exceptionnel"),
    ("residu_absorbe", "Résidu absorbé"),
    ("creance_irrecouvrable", "Créance irrécouvrable"),
    ("avoir_applique", "Avoir appliqué"),
    ("avoir_accorde", "Avoir accordé"),
    ("avoir_rembourse", "Avoir remboursé"),
    ("avoir_reactive", "Avoir réactivé"),
    ("expiration_avoirs", "Avoirs expirés"),
    ("retour_enregistre", "Retour client"),
    ("retour_sans_facture", "Retour sans facture"),
    ("retour_fournisseur", "Retour fournisseur"),
    ("piece_convertie", "Pièce convertie"),
    ("piece_dupliquee", "Pièce dupliquée"),
    ("piece_annulee", "Pièce annulée"),
    ("original_reimprime", "Original réimprimé"),
    ("facture_annulee_par_avoir", "Facture annulée par avoir"),
    ("commande_livree_facturee", "Commande livrée et facturée"),
    ("livraison_enregistree", "Livraison enregistrée"),
    ("achat_enregistre", "Achat"),
    ("facture_fournisseur_validee", "Facture fournisseur validée"),
    ("paiement_fournisseur", "Paiement fournisseur"),
    ("paiement_fournisseur_annule", "Paiement fournisseur annulé"),
    ("depense", "Dépense de caisse"),
    ("cheque_statut", "Chèque"),
    ("transfert", "Transfert entre magasins"),
    ("client_modifie", "Fiche client modifiée"),
    ("passage_promu", "Client de passage devenu client ordinaire"),
    // Lot D.10 : la fiche de passage et son histoire passent a un client.
    ("passage_rattache", "Client de passage rattaché à un client"),
    ("menu_modifie", "Menu réglé"),
    ("suivi_stock_change", "Suivi du stock d'un article changé"),
    ("depot_desactive_avec_stock", "Magasin désactivé"),
    ("depot_reactive", "Magasin réactivé"),
    ("utilisateur_cree", "Utilisateur créé"),
    ("utilisateur_desactive", "Compte désactivé"),
    ("utilisateur_reactive", "Compte réactivé"),
    ("role_change", "Rôle changé"),
    // D73 : le mot de passe oublié.
    ("mot_de_passe_reinitialise", "Mot de passe remis par un autre"),
    ("mot_de_passe_repris", "Mot de passe repris avec le code de secours"),
    ("code_secours_cree", "Code de secours créé"),
    ("plafonds_modifies", "Plafonds modifiés"),
    ("droits_dossiers_modifies", "Dossiers d'un compte modifiés"),
    ("dossier_cree", "Dossier créé"),
    ("dossier_renomme", "Dossier renommé"),
    // D43 : l'assistant du premier démarrage.
    ("assistant_dossier_fait", "Dossier créé par l'assistant"),
    ("reglages_dossier_modifies", "Réglages du dossier modifiés"),
    // D44 : les imports.
    ("import_articles", "Import d'articles"),
    ("import_fournisseurs", "Import de fournisseurs"),
    ("sous_compte_cree", "Sous-compte créé"),
    ("affectation_modifiee", "Affectation comptable modifiée"),
    ("employe_cree", "Personne ajoutée au personnel"),
    ("employe_modifie", "Fiche du personnel modifiée"),
    ("employe_parti", "Départ du personnel"),
    ("employe_revenu", "Retour dans le personnel"),
    ("avance_donnee", "Avance sur salaire"),
    ("avance_annulee", "Avance annulée"),
    ("avance_trop_verse", "Versé en trop, repris en avance"),
    ("paie_preparee", "Fiche de paie préparée"),
    ("paie_supprimee", "Brouillon de paie jeté"),
    ("paie_validee", "Fiche de paie validée"),
    ("paie_rectificative", "Fiche de paie rectificative ouverte"),
    ("paie_versee", "Salaire versé"),
    ("cotisation_modifiee", "Cotisation réglée"),
    ("cotisation_retiree", "Cotisation retirée"),
    ("dossier_d_origine", "Dossier d'origine nommé et daté"),
    ("exercice_ouvert", "Exercice ouvert"),
    ("exercice_prolonge", "Exercice prolongé"),
    ("exercice_coupe", "Exercice coupé"),
    ("exercice_clos", "Exercice clos"),
    ("sauvegarde", "Sauvegarde"),
    ("entretien", "Entretien de la base"),
    // Lot C.5 : le patron confirme l'heure de l'ordinateur qui garde la
    // base (ancienne et nouvelle reference au detail).
    ("horloge_confirmee", "Heure de l'ordinateur confirmée"),
    // 27/10/2026 : le port ou l'ecoute du serveur, changes depuis sa
    // console (ancien et nouveau « ecoute:port » au detail).
    ("reseau_serveur_modifie", "Port ou écoute du serveur changé"),
    ("anomalie", "Anomalie"),
];

pub fn libelle_type(t: &str) -> String {
    TYPES
        .iter()
        .find(|(k, _)| *k == t)
        .map(|(_, l)| l.to_string())
        .unwrap_or_else(|| t.replace('_', " "))
}

/// Une page de l'historique : au moins 1 ligne, au plus 200.
pub fn borner_page(par_page: i64) -> i64 {
    par_page.clamp(1, 200)
}

/// Un jour saisi (`AAAA-MM-JJ`), ou rien. Une date illisible ne filtre
/// pas en silence : elle est refusee.
pub fn jour_filtre(d: Option<&str>) -> Result<Option<String>, String> {
    match d.map(str::trim).filter(|d| !d.is_empty()) {
        None => Ok(None),
        Some(d) => crate::coeur::dates::jour(d)
            .map(|j| Some(j.format("%Y-%m-%d").to_string()))
            .ok_or_else(|| format!("Date illisible : « {d} »")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_type_connu_est_dit_en_francais() {
        assert_eq!(libelle_type("reglement_annule"), "Règlement annulé");
        assert_eq!(libelle_type("vente_creee"), "Vente");
        assert_eq!(libelle_type(crate::reseau_serveur::TYPE_JOURNAL), "Port ou écoute du serveur changé");
    }

    #[test]
    fn un_type_inconnu_reste_lisible() {
        assert_eq!(libelle_type("chose_nouvelle"), "chose nouvelle");
    }

    #[test]
    fn les_types_sont_uniques() {
        let mut vus = std::collections::HashSet::new();
        for (t, _) in TYPES {
            assert!(vus.insert(*t), "doublon : {t}");
        }
    }

    #[test]
    fn une_page_reste_raisonnable() {
        assert_eq!(borner_page(0), 1);
        assert_eq!(borner_page(50), 50);
        assert_eq!(borner_page(10_000), 200);
    }

    #[test]
    fn un_jour_se_lit_ou_se_refuse() {
        assert_eq!(jour_filtre(None).unwrap(), None);
        assert_eq!(jour_filtre(Some(" ")).unwrap(), None);
        assert_eq!(jour_filtre(Some("2026-09-03")).unwrap().as_deref(), Some("2026-09-03"));
        assert!(jour_filtre(Some("03/09/2026")).is_err());
    }
}
