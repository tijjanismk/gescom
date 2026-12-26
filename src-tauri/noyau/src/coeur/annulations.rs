//! Ce qu'une annulation rend (lot 4 de la revue, D63).
//!
//! Regles pures : ce qui a ete verse sur une vente et deja rendu, ce que
//! vaut encore un avoir face a une vente, et ce que le fournisseur doit
//! quand on annule un achat. Une annulation rend ce qui a ete VERSE —
//! ni la dette, ni ce qu'un retour a deja rendu.

use std::collections::HashMap;

/// L'argent d'une vente, lu une fois pour un geste.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Versements {
    /// Ce que la vente vaut.
    pub total: i64,
    /// Tous les paiements, dette eteinte par un retour comprise.
    pub paye: i64,
    /// L'argent reellement recu (ni `retour`, ni `avoir`).
    pub verse: i64,
    /// Ce qu'il a paye avec un avoir : un credit consomme, qui revient en
    /// avoir, jamais en especes (D15).
    pub verse_avoir: i64,
    /// Les especes deja ressorties par les retours de cette vente.
    pub rembourse: i64,
    /// Les avoirs deja nes des retours de cette vente.
    pub avoirs_rendus: i64,
}

impl Versements {
    pub fn reste_du(&self) -> i64 {
        (self.total - self.paye).max(0)
    }
    pub fn plafond_especes(&self) -> i64 {
        self.verse - self.rembourse
    }
    pub fn plafond_total(&self) -> i64 {
        self.verse + self.verse_avoir - self.rembourse - self.avoirs_rendus
    }

    /// Ce que le client recoit quand `credit` de marchandise revient : la
    /// dette s'eteint d'abord (D33), puis chaque part sous sa forme.
    /// Rend (especes, avoir).
    pub fn rendre(&self, credit: i64) -> (i64, i64) {
        let part_client = credit - credit.min(self.reste_du());
        let (especes, avoir, _) =
            super::calcul::repartir_retour(part_client, self.plafond_especes(), self.plafond_total());
        (especes, avoir)
    }

    /// Annuler un reglement rend `montant` au client : encore faut-il
    /// qu'un retour ne le lui ait pas deja rendu.
    pub fn peut_rendre_reglement(&self, montant: i64, en_avoir: bool) -> Result<(), String> {
        let plafond = if en_avoir { self.plafond_total() } else { self.plafond_total().min(self.plafond_especes()) };
        if montant > plafond {
            return Err("Un retour a déjà rendu ce règlement au client, en tout ou en partie : \
                        l'annuler lui rendrait deux fois la même somme."
                .to_string());
        }
        Ok(())
    }
}

/// Ce qu'un avoir paie d'une vente : jamais plus qu'elle ne doit, et rien
/// sur une vente annulee ou irrecouvrable.
pub fn avoir_applicable(statut_vente: &str, total: i64, paye: i64, demande: i64) -> Result<i64, String> {
    super::calcul::peut_regler(statut_vente)?;
    Ok(demande.min(super::calcul::reste_exigible(total, paye)).max(0))
}

/// Les especes qui sortent du tiroir quand un article revient (A11) : le
/// plafond de remboursement ne se juge que sur elles. Garder un avoir ne
/// sort rien ; un echange ne sort que son reliquat, juge a sa sortie.
pub fn especes_sorties(mode_resolution: &str, part_especes: i64) -> i64 {
    if mode_resolution == "remboursement" { part_especes } else { 0 }
}

/// Ce qui reste a rendre de chaque ligne d'une facture fournisseur,
/// compte en unite de base : (article, quantite, facteur) et ce que les
/// retours de cette facture ont deja renvoye par article.
pub fn restant_a_rendre(lignes: &[(String, f64, f64)], deja: &HashMap<String, f64>) -> Vec<f64> {
    let mut deja = deja.clone();
    lignes
        .iter()
        .map(|(article, quantite, facteur)| {
            let rendu = deja.entry(article.clone()).or_insert(0.0);
            let en_base = quantite * facteur;
            let pris = rendu.min(en_base);
            *rendu -= pris;
            let reste = if *facteur > 0.0 { (en_base - pris) / facteur } else { 0.0 };
            if reste > 1e-9 { reste } else { 0.0 }
        })
        .collect()
}

/// Ce que devient l'argent d'un achat qu'on annule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AchatAnnule {
    /// Ce que le fournisseur remet dans le tiroir.
    pub entree: i64,
    /// L'avoir vient-il en deduction de ce qu'on lui doit ?
    pub avoir_ouvert: bool,
    /// La facture sort-elle des comptes ?
    pub facture_annulee: bool,
}

/// `verse` : paye sur cette facture ; `deja_rendu` : la valeur de ses
/// retours precedents ; `total` : celle de l'avoir qui solde.
///
/// La facture et l'avoir ne se retranchent pas tous les deux d'une dette
/// jamais payee : c'etait un credit invente (B4). Quand ni « tout paye »
/// ni « rien paye » ne tombe juste, la facture RESTE, soldee par son
/// avoir comme apres un retour ordinaire — c'est la seule ecriture qui
/// laisse exactement ce que le fournisseur doit.
pub fn juger_achat_annule(verse: i64, deja_rendu: i64, total: i64, rembourse: bool) -> Result<AchatAnnule, String> {
    let du = verse - deja_rendu;
    if rembourse {
        if du <= 0 {
            return Err("Rien n'a été payé sur cette facture : le fournisseur n'a rien à rembourser. \
                        Choisir l'avoir, qui efface la dette."
                .to_string());
        }
        return Ok(AchatAnnule { entree: du, avoir_ouvert: false, facture_annulee: true });
    }
    Ok(AchatAnnule {
        entree: 0,
        avoir_ouvert: du != 0,
        facture_annulee: du == 0 || du == total,
    })
}

/// Ce qu'une facture fournisseur demande encore de payer. `avoirs` : la
/// valeur de ses avoirs non rembourses.
///
/// 40 000 achetes, 10 000 rendus en avoir : 30 000 (choix du proprietaire,
/// 26/12/2026). Payer davantage sortirait du tiroir un argent qu'on ne doit
/// pas. La dette du FOURNISSEUR ne passe pas par ici : elle additionne deja
/// la facture et son avoir, chacun a sa valeur.
pub fn reste_a_payer(total: i64, paye: i64, avoirs: i64) -> i64 {
    super::calcul::reste_exigible(total, paye + avoirs)
}

/// Ce que chaque avoir garde a deduire ailleurs, du plus ancien au plus
/// recent : sa valeur, moins ce que sa facture en a pris. Le reste de la
/// facture et ces credits font ensemble ce que l'on doit : montrer l'avoir
/// entier a cote d'un reste deja baisse le comptait deux fois.
pub fn credits_restants(total: i64, paye: i64, avoirs: &[i64]) -> Vec<i64> {
    let mut a_couvrir = (total - paye).max(0);
    avoirs
        .iter()
        .map(|&avoir| {
            let pris = avoir.min(a_couvrir);
            a_couvrir -= pris;
            avoir - pris
        })
        .collect()
}

/// Un reglement qui vise une facture dont une part est repartie ne depasse
/// pas ce qu'elle demande encore. Sans avoir, rien ne change : le trop-paye
/// reste une avance.
pub fn juger_reglement(total: i64, paye: i64, avoirs: i64, montant: i64) -> Result<(), String> {
    let reste = reste_a_payer(total, paye, avoirs);
    if avoirs <= 0 || montant <= reste {
        return Ok(());
    }
    if reste == 0 {
        return Err("Cette facture est soldée par son avoir : sa marchandise est repartie, il n'y a plus rien \
                    à payer dessus. Pour une autre dette, régler depuis la fiche du fournisseur."
            .to_string());
    }
    Err(format!(
        "Une partie de cette facture a été rendue en avoir : il reste {reste} F à payer dessus, pas {montant} F."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_facture_ne_demande_que_ce_qui_n_est_ni_paye_ni_rendu() {
        // 40 000, 15 000 verses, tout rendu : l'ecran proposait 25 000.
        assert_eq!(reste_a_payer(40_000, 15_000, 40_000), 0);
        assert_eq!(reste_a_payer(5_000, 0, 5_000), 0);
        assert_eq!(reste_a_payer(5_000, 2_000, 3_000), 0);
        assert_eq!(reste_a_payer(5_000, 2_000, 0), 3_000, "sans avoir");
        // Rendue en partie : la difference (choix du proprietaire).
        assert_eq!(reste_a_payer(40_000, 0, 10_000), 30_000);
        assert_eq!(reste_a_payer(40_000, 5_000, 10_000), 25_000);
        // Un retour sans la TVA laisse la TVA due.
        assert_eq!(reste_a_payer(5_900, 0, 5_000), 900);
    }

    #[test]
    fn un_avoir_ne_garde_que_ce_que_sa_facture_n_a_pas_pris() {
        assert_eq!(credits_restants(40_000, 0, &[10_000]), [0]);
        assert_eq!(credits_restants(40_000, 35_000, &[10_000]), [5_000]);
        assert_eq!(credits_restants(40_000, 25_000, &[10_000, 10_000]), [0, 5_000]);
        assert_eq!(credits_restants(40_000, 40_000, &[10_000, 3_000]), [10_000, 3_000]);
        assert_eq!(credits_restants(40_000, 45_000, &[10_000]), [10_000], "le trop-paye est une avance, pas un credit d'avoir");
    }

    #[test]
    fn un_reglement_ne_depasse_pas_le_reste_d_un_achat_rendu() {
        assert!(juger_reglement(40_000, 0, 10_000, 30_000).is_ok());
        assert!(juger_reglement(40_000, 0, 10_000, 30_001).unwrap_err().contains("30000 F"));
        assert!(juger_reglement(40_000, 15_000, 40_000, 1).unwrap_err().contains("soldée"));
        assert!(juger_reglement(40_000, 0, 0, 50_000).is_ok(), "sans avoir, une avance reste permise");
    }

    fn v(total: i64, paye: i64, verse: i64, verse_avoir: i64, rembourse: i64, avoirs_rendus: i64) -> Versements {
        Versements { total, paye, verse, verse_avoir, rembourse, avoirs_rendus }
    }

    #[test]
    fn on_rend_ce_qui_a_ete_verse_apres_la_dette() {
        // Impaye : rien a rendre.
        assert_eq!(v(10_000, 0, 0, 0, 0, 0).rendre(10_000), (0, 0));
        // 4 000 verses sur 10 000.
        assert_eq!(v(10_000, 4_000, 4_000, 0, 0, 0).rendre(10_000), (4_000, 0));
        // La dette eteinte par un retour n'est pas un versement (B11).
        assert_eq!(v(130_000, 130_000, 100_000, 0, 0, 0).rendre(100_000), (100_000, 0));
        // L'argent en argent, l'avoir en avoir (D15).
        assert_eq!(v(10_000, 10_000, 6_000, 4_000, 0, 0).rendre(10_000), (6_000, 4_000));
    }

    #[test]
    fn un_reglement_deja_rendu_ne_se_rend_pas_deux_fois() {
        assert!(v(10_000, 10_000, 0, 10_000, 0, 0).peut_rendre_reglement(10_000, true).is_ok());
        assert!(v(10_000, 10_000, 0, 10_000, 0, 10_000).peut_rendre_reglement(10_000, true).is_err());
        assert!(v(10_000, 10_000, 10_000, 0, 4_000, 0).peut_rendre_reglement(10_000, false).is_err());
        // Rendu en avoir plutot qu'en especes : deja rendu quand meme.
        assert!(v(10_000, 10_000, 10_000, 0, 0, 10_000).peut_rendre_reglement(10_000, false).is_err());
    }

    #[test]
    fn un_avoir_ne_paie_que_ce_qui_est_du() {
        assert_eq!(avoir_applicable("creance_ouverte", 10_000, 0, 50_000), Ok(10_000));
        assert_eq!(avoir_applicable("partiellement_payee", 10_000, 7_000, 2_000), Ok(2_000));
        assert_eq!(avoir_applicable("payee", 10_000, 10_000, 2_000), Ok(0));
        assert!(avoir_applicable("annulee", 10_000, 0, 1).is_err());
        assert!(avoir_applicable("irrecouvrable", 10_000, 0, 1).is_err());
    }

    #[test]
    fn garder_un_avoir_ne_sort_pas_un_franc() {
        assert_eq!(especes_sorties("remboursement", 80_000), 80_000);
        assert_eq!(especes_sorties("avoir_conserve", 80_000), 0);
        assert_eq!(especes_sorties("echange", 80_000), 0);
    }

    #[test]
    fn ce_qui_est_deja_reparti_ne_repart_pas() {
        let l = |a: &str, q: f64, f: f64| (a.to_string(), q, f);
        let deja = HashMap::from([("riz".to_string(), 60.0)]);
        // Un sac de 50 et 30 kg au detail : 60 kg rendus, il reste 20 kg.
        assert_eq!(restant_a_rendre(&[l("riz", 1.0, 50.0), l("riz", 30.0, 1.0), l("sel", 2.0, 1.0)], &deja), vec![0.0, 20.0, 2.0]);
    }

    #[test]
    fn le_fournisseur_ne_doit_que_ce_qu_on_lui_a_paye() {
        let a = |entree, avoir_ouvert, facture_annulee| Ok(AchatAnnule { entree, avoir_ouvert, facture_annulee });
        // Dette laissee = facture restante - avoir ouvert - verse : elle
        // vaut toujours -(verse - deja rendu).
        assert_eq!(juger_achat_annule(0, 0, 5_000, false), a(0, false, true));
        assert_eq!(juger_achat_annule(5_000, 0, 5_000, false), a(0, true, true));
        assert_eq!(juger_achat_annule(2_000, 0, 5_000, false), a(0, true, false));
        assert_eq!(juger_achat_annule(0, 1_500, 3_500, false), a(0, true, false));
        assert_eq!(juger_achat_annule(2_000, 0, 5_000, true), a(2_000, false, true));
        assert!(juger_achat_annule(0, 0, 5_000, true).is_err());
    }
}
