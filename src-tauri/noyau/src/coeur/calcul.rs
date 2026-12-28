//! Calculs métier purs — sans I/O, sans état.
//! §13 : montants en i64, jamais Float pour l'argent.

/// Montant d'une ligne = prix unitaire × quantité, arrondi au franc.
pub fn montant_ligne(prix_pratique: i64, quantite: f64) -> i64 {
    (prix_pratique as f64 * quantite).round() as i64
}

/// Total d'une vente = somme des montants de ses lignes.
pub fn total_vente(montants: &[i64]) -> i64 {
    montants.iter().sum()
}

/// Somme des paiements enregistrés sur une vente.
pub fn total_paye(paiements: &[i64]) -> i64 {
    paiements.iter().sum()
}

/// Reste dû = total de la vente - somme des paiements.
/// Peut être négatif en cas de surpaiement (à traiter par l'appelant).
pub fn reste_du(total: i64, paiements: &[i64]) -> i64 {
    total - total_paye(paiements)
}

/// Répartit un règlement global sur des factures, de la plus ancienne
/// à la plus récente.
///
/// Pourquoi cette fonction existe : un paiement fournisseur global était
/// enregistré avec `piece_id = NULL`, et la répartition n'était calculée
/// qu'EN MÉMOIRE pour poser un statut. Tous les écrans qui lisent le
/// payé d'une facture le font par `WHERE pf.piece_id = pc.id` — un
/// paiement sans `piece_id` n'appartient à aucune facture. Résultat : la
/// pièce affichait « Payé » et un reste dû égal au total, sur la même
/// ligne. La fiche fournisseur, elle, sommait tous les paiements du
/// tiers et paraissait juste : deux écrans, deux vérités.
///
/// La répartition doit donc être ÉCRITE, pas devinée à la lecture.
///
/// `factures` : (identifiant, reste dû), déjà triées de la plus ancienne
/// à la plus récente. Retourne les parts à imputer ; un éventuel surplus
/// revient en `None` — le patron a payé plus qu'il ne devait, l'argent
/// est bien sorti du tiroir et doit rester enregistré comme avance.
pub fn repartir_reglement<T: Clone>(
    montant: i64,
    factures: &[(T, i64)],
) -> Vec<(Option<T>, i64)> {
    let mut parts = Vec::new();
    let mut reste = montant.max(0);

    for (id, du) in factures {
        if reste == 0 {
            break;
        }
        // Une facture au reste nul ou négatif ne prend rien : sinon un
        // sur-paiement ancien absorberait le règlement d'une facture
        // réellement due.
        let du = (*du).max(0);
        if du == 0 {
            continue;
        }
        let part = reste.min(du);
        parts.push((Some(id.clone()), part));
        reste -= part;
    }

    if reste > 0 {
        parts.push((None, reste));
    }
    parts
}

/// Ce qu'une annulation de règlement doit faire au tiroir.
///
/// Deux situations que tout oppose, et les confondre fausse soit les
/// livres, soit la caisse :
///
///   - **Erreur de saisie** : l'argent n'a jamais bougé. Le paiement
///     était une fiction, la ligne de caisse aussi.
///   - **Remboursement** : l'argent a bien bougé, et on le rend. Une
///     somme traverse réellement le tiroir aujourd'hui.
///
/// Le cas subtil est l'erreur de saisie sur une session DÉJÀ CLÔTURÉE :
/// le caissier a compté le tiroir ce soir-là, et l'écart a absorbé la
/// ligne fantôme. Poster un mouvement aujourd'hui compterait le problème
/// une seconde fois et créerait un écart qui n'existe pas.
///
/// La règle vaut pour les DEUX côtés, parce qu'elle ne parle que de
/// symétrie : annuler un encaissement client fait sortir l'argent,
/// annuler un versement au fournisseur le fait rentrer. Le sens est
/// donc décidé par l'appelant ; ici on ne dit que « contre-passer ou
/// non ». Nommer la variante `Sortie` aurait obligé le côté fournisseur
/// à écrire une entrée en lisant `Sortie`.
#[derive(Debug, PartialEq)]
pub enum EffetCaisse {
    /// Un mouvement de sens INVERSE au paiement d'origine, à enregistrer
    /// dans la session ouverte.
    ContrePassation,
    /// Rien : soit l'argent n'a jamais touché le tiroir (avoir), soit
    /// la clôture a déjà réglé la question.
    Aucun,
}

/// `touche_la_caisse` : faux pour un règlement par avoir, qui n'a jamais
/// fait bouger un franc dans le tiroir.
/// `dans_session_ouverte` : le paiement annulé a-t-il été saisi pendant
/// la session de caisse encore ouverte aujourd'hui.
pub fn effet_caisse_annulation(
    remboursement: bool,
    dans_session_ouverte: bool,
    touche_la_caisse: bool,
) -> EffetCaisse {
    if !touche_la_caisse {
        return EffetCaisse::Aucun;
    }
    if remboursement {
        // L'argent bouge physiquement, quelle que soit la session
        // d'origine.
        return EffetCaisse::ContrePassation;
    }
    // Erreur de saisie : ne corriger que ce qui est encore corrigeable.
    if dans_session_ouverte { EffetCaisse::ContrePassation } else { EffetCaisse::Aucun }
}

/// Sous ce seuil, un reste dû n'est plus recouvrable : la plus petite
/// pièce en circulation vaut 5 F. `CAST` tronquant en SQLite (D31), un
/// résidu d'arrondi laisserait sinon la créance ouverte pour toujours.
pub const SEUIL_SOLDE: i64 = 5;

/// Reste dû réellement exigible. Absorbe les résidus d'arrondi (D41).
///
/// Ne modifie AUCUN montant : ferme un statut, rien de plus. Aucun
/// paiement n'est créé, la caisse ne bouge pas.
pub fn reste_exigible(total: i64, montant_paye: i64) -> i64 {
    let reste = total - montant_paye;
    if reste <= 0 {
        return 0; // soldee, ou trop-percu
    }
    // Un residu naît d'un arrondi SUR un encaissement. Sans encaissement,
    // une petite vente reste une creance : sinon un total de 3 F se
    // solderait tout seul, sans qu'un franc entre en caisse.
    if montant_paye > 0 && reste <= SEUIL_SOLDE { 0 } else { reste }
}

/// Le prix d'achat d'une unite de vente, ramene a l'unite de base : le
/// stock compte en unites de base, son prix aussi (un carton de 12 a
/// 6 000 F : 500 F la piece).
pub fn prix_en_unite_de_base(prix: i64, facteur: f64) -> i64 {
    if facteur > 0.0 { (prix as f64 / facteur).round() as i64 } else { prix }
}

/// Le residu a solder MAINTENANT, au moment du reglement qui le cree
/// (D41) : 0 s'il n'y en a pas.
///
/// Un residu est un reste de 1 a `SEUIL_SOLDE` francs laisse par un
/// encaissement — meme regle que `reste_exigible`, dont il est l'ecart :
/// sans encaissement, une petite vente reste une creance ; un reste nul
/// ou negatif (trop-percu) n'est pas un residu.
pub fn residu_a_solder(total: i64, montant_paye: i64) -> i64 {
    let reste = total - montant_paye;
    if reste > 0 && reste_exigible(total, montant_paye) == 0 { reste } else { 0 }
}

#[cfg(test)]
mod tests_residu {
    use super::*;

    #[test]
    fn un_residu_de_cinq_francs_se_solde_six_non() {
        assert_eq!(residu_a_solder(10_000, 9_995), 5);
        assert_eq!(residu_a_solder(10_000, 9_999), 1);
        assert_eq!(residu_a_solder(10_000, 9_994), 0, "6 F restent dus");
    }

    #[test]
    fn ni_vente_soldee_ni_trop_percu_ni_vente_sans_encaissement() {
        assert_eq!(residu_a_solder(10_000, 10_000), 0);
        assert_eq!(residu_a_solder(10_000, 12_000), 0);
        assert_eq!(residu_a_solder(3, 0), 0, "une vente de 3 F impayee reste une creance");
    }
}

/// L'argent vraiment encaisse sur une vente ou une facture : tout ce
/// qui est paye, moins la part de la dette eteinte par un retour
/// (paiement `mode = 'retour'`).
///
/// `total_paye` garde cette part — c'est elle qui fait le reste du, et
/// le reste du ne change pas. Mais un « paye », un « acompte recu » ou
/// un « encaisse » qui la compterait annoncerait de l'argent qui n'est
/// jamais entre dans le tiroir : le client a rendu la marchandise, il
/// n'a rien verse.
pub fn encaisse(total_paye: i64, eteint_par_retour: i64) -> i64 {
    total_paye - eteint_par_retour
}

/// L'acompte d'une facture imprimee : tout ce qui est paye, moins ce qui
/// n'est pas de l'argent verse — la dette eteinte par un retour et la
/// part reglee par un avoir (paiement `mode = 'avoir'`).
///
/// Les deux restent dans `total_paye`, qui fait le reste du : sans la
/// part de l'avoir, la facture imprimait comme due une somme que le
/// client ne doit plus. Chacune a sa ligne sur le papier.
pub fn acompte_verse(total_paye: i64, eteint_par_retour: i64, regle_par_avoir: i64) -> i64 {
    encaisse(total_paye, eteint_par_retour) - regle_par_avoir
}

/// Le mode du paiement qu'ecrit un retour sur une vente a credit : la
/// dette eteinte par la marchandise rendue.
pub const MODE_ETEINT_PAR_RETOUR: &str = "retour";

/// Refuse un geste de reglement sur la dette eteinte par un retour (D53).
///
/// Ce n'est pas un reglement : aucun argent n'est entre. L'annuler
/// « avec remboursement » sortirait du tiroir de l'argent qu'aucun client
/// n'a verse, et son « recu de reglement » attesterait un versement qui
/// n'a pas eu lieu. Le justificatif du retour est sa piece d'avoir.
/// `refus` dit ce qu'on ne fait pas (« elle ne s'annule pas »).
pub fn refuser_si_eteint_par_retour(mode: &str, refus: &str) -> Result<(), String> {
    if mode == MODE_ETEINT_PAR_RETOUR {
        return Err(format!(
            "Cette ligne est la dette éteinte par un retour de marchandise : \
             aucun argent n'est entré, {}. Le retour se justifie par sa \
             pièce d'avoir.",
            refus
        ));
    }
    Ok(())
}

/// La valeur d'un article rendu en echange, qui paie l'article pris (D75),
/// n'est pas un reglement : l'argent est entre avec la premiere vente. Ni
/// annulation, ni recu. `origine` : celle du paiement.
pub fn refuser_si_reportee(origine: &str, refus: &str) -> Result<(), String> {
    if origine == REPORT_ARGENT {
        return Err(format!(
            "Cette ligne est la valeur de l'article rendu en échange : {refus}. \
             Si l'article pris revient, faire un retour sur sa facture."
        ));
    }
    Ok(())
}

/// Le mode de resolution d'un retour qui ne se deduit PAS du chiffre
/// d'affaires : l'echange d'AVANT le 28/12/2026 (D75). Depuis, l'article
/// rendu se deduit et l'article pris est une vente (`ECHANGE_VENDU`) ; les
/// anciens gestes gardent leur regle, leur remplacement n'est dans aucune
/// vente.
///
/// Un tel echange ne rend pas la vente : la marchandise rendue part vers un
/// autre article, que le client emporte, et le credit du retour finance
/// ce remplacement — c'est deja pourquoi il n'eteint aucune dette (D33).
/// Le remplacement ne s'ecrit pas comme une vente (aucune `ligne_vente`) :
/// deduire l'echange ferait disparaitre du chiffre une marchandise
/// pourtant sortie. Limite assumee : la difference d'un echange (le
/// reliquat rendu ou le complement paye) ne bouge pas le chiffre.
pub const RETOUR_HORS_CA: &str = "echange";

/// Ce que porte la ligne `retour` d'un echange depuis D75 : un retour comme
/// un autre, dont la valeur paie une nouvelle vente.
pub const ECHANGE_VENDU: &str = "echange_vendu";

/// `avoir.origine` : la valeur de l'article rendu, passee sur la vente de
/// l'article pris — sa part payee en argent, et sa part payee avec un avoir
/// (D15 : elle ne redeviendra jamais des especes). Consommees en naissant.
pub const REPORT_ARGENT: &str = "echange";
pub const REPORT_AVOIR: &str = "echange_avoir";

/// `avoir.origine` : ce qu'un article pris, en revenant, a rendu a la vente
/// d'ou venait sa valeur — elle devait de nouveau. Se retranche du report.
pub const REPRIS_ARGENT: &str = "echange_repris";
pub const REPRIS_AVOIR: &str = "echange_avoir_repris";

/// Ce que vaut encore la valeur reportee sur une vente, sous chaque forme.
///
/// `argent`, `avoir` : ce qui a ete reporte, moins ce qui en a ete repris.
/// `especes_avant`, `total_avant` : ce que la premiere vente peut encore
/// rendre (`Versements::plafond_especes` / `plafond_total`). Negatifs, un de
/// ses paiements a ete defait apres l'echange (cheque rejete) : elle a
/// donne plus qu'elle n'avait recu, et le report ne vaut que le reste. Si le
/// total tient mais pas l'argent, c'etait un avoir.
pub fn report_effectif(argent: i64, avoir: i64, especes_avant: i64, total_avant: i64) -> (i64, i64) {
    let total = (argent + avoir - (-total_avant).max(0)).max(0);
    let en_argent = (argent - (-especes_avant).max(0)).clamp(0, total);
    (en_argent, total - en_argent)
}

/// Le chiffre d'affaires net d'une periode : les ventes de la periode
/// moins les retours DATES dans la periode, quelle que soit la date de
/// la vente rendue.
///
/// C'est l'usage d'un avoir (OHADA) : un retour se compte le jour ou il
/// a lieu, et le chiffre d'un mois clos ne bouge plus apres coup. Un
/// mois peut donc finir negatif — des retours d'anciennes ventes, peu
/// de ventes nouvelles — et il faut le montrer tel quel.
pub fn ca_net(brut: i64, retours: i64) -> i64 {
    brut - retours
}

#[cfg(test)]
mod tests_ca_net {
    use super::*;

    #[test]
    fn le_chiffre_net_deduit_les_retours_de_la_periode() {
        assert_eq!(ca_net(10_000, 0), 10_000);
        assert_eq!(ca_net(10_000, 2_500), 7_500);
        // Un mois de retours sans ventes nouvelles : negatif, pas 0.
        assert_eq!(ca_net(0, 3_000), -3_000);
    }

    #[test]
    fn l_encaisse_ne_compte_pas_la_dette_eteinte_par_un_retour() {
        // Credit de 3 000 jamais regle, tout rendu : paye 3 000, encaisse 0.
        assert_eq!(encaisse(3_000, 3_000), 0);
        // Acompte de 1 000, puis un retour qui eteint 500.
        assert_eq!(encaisse(1_500, 500), 1_000);
        assert_eq!(encaisse(1_000, 0), 1_000);
    }

    #[test]
    fn l_acompte_imprime_ne_compte_ni_le_retour_ni_l_avoir() {
        // Facture de 10 000 : 3 000 d'avoir, 2 000 en especes.
        assert_eq!(acompte_verse(5_000, 0, 3_000), 2_000);
        // Tout par avoir : rien de verse.
        assert_eq!(acompte_verse(10_000, 0, 10_000), 0);
        assert_eq!(acompte_verse(4_000, 1_000, 1_000), 2_000);
    }

    #[test]
    fn la_dette_eteinte_par_un_retour_ne_s_annule_ni_ne_s_imprime_en_recu() {
        assert!(refuser_si_eteint_par_retour("retour", "elle ne s'annule pas").is_err());
        assert!(refuser_si_eteint_par_retour("especes", "elle ne s'annule pas").is_ok());
        assert!(refuser_si_eteint_par_retour("avoir", "elle n'a pas de reçu").is_ok());
    }
}

#[derive(Debug, PartialEq)]
pub enum StatutVente {
    Payee,
    PartiellementPayee,
    CreanceOuverte,
}

/// Statut d'une vente à partir de son total et du **montant déjà encaissé**.
///
/// Attention : Le second argument est le montant PAYÉ, pas le reste dû.
/// Pour partir d'un reste, utiliser `statut_vente_depuis_reste`.
pub fn statut_vente(total: i64, montant_paye: i64) -> StatutVente {
    if reste_exigible(total, montant_paye) == 0 {
        StatutVente::Payee
    } else if montant_paye > 0 {
        StatutVente::PartiellementPayee
    } else {
        StatutVente::CreanceOuverte
    }
}

/// Variante prenant le reste dû — évite l'inversion d'argument.
pub fn statut_vente_depuis_reste(total: i64, reste: i64) -> StatutVente {
    statut_vente(total, total - reste)
}

/// Un règlement ORDINAIRE peut-il se poser sur cette vente ?
///
/// Une créance passée en irrécouvrable a été SORTIE des comptes, motif à
/// l'appui. La régler comme si de rien n'était recalculait le statut et
/// la faisait revenir « partiellement payée » en silence, la ligne
/// d'irrécouvrable restant en place : deux vérités. L'argent qui
/// revient malgré tout passe par un règlement EXCEPTIONNEL, qui laisse
/// la trace de ce qu'il est. Une vente annulée ne se règle pas non plus.
pub fn peut_regler(statut_vente: &str) -> Result<(), String> {
    match statut_vente {
        "irrecouvrable" => Err(
            "Créance passée en irrécouvrable — elle ne se règle pas comme \
             une autre. Passer par un règlement exceptionnel."
                .to_string(),
        ),
        "annulee" => Err("Vente annulée — rien à régler.".to_string()),
        _ => Ok(()),
    }
}

/// Le mot écrit en base pour ce statut.
pub fn libelle_statut_vente(statut: &StatutVente) -> &'static str {
    match statut {
        StatutVente::Payee => "payee",
        StatutVente::PartiellementPayee => "partiellement_payee",
        StatutVente::CreanceOuverte => "creance_ouverte",
    }
}

/// Ce que le client doit encore sur cette vente — LA définition d'une
/// créance (I4). Une vente annulée ou irrécouvrable n'en est pas une,
/// quel que soit son reste ; un résidu de `SEUIL_SOLDE` non plus (D41).
///
/// Se juge vente par vente, puis s'additionne : le trop-perçu de l'une ne
/// paie pas l'autre.
pub fn creance(statut: &str, total: i64, montant_paye: i64) -> i64 {
    match statut {
        "creance_ouverte" | "partiellement_payee" => reste_exigible(total, montant_paye),
        _ => 0,
    }
}

/// Une ligne de facture qui vaut `montant`, écrite en prix unitaires
/// ENTIERS : `(quantité, prix)`, une part ou deux (A9).
///
/// 2 000 vis pour 29 100 F font 14,55 F l'une : aucun prix entier ne
/// convient, 15 F réclamaient 900 F de trop. 1 100 à 15 F et 900 à 14 F
/// tombent juste, au franc, pour toute quantité — au poids aussi.
///
/// Les lectures font `CAST(SUM(prix × quantité))`, et SQLite tronque :
/// 56,999… y ferait 56. Quand un produit n'est pas un nombre entier de
/// francs, la quantité est donc relevée de `MARGE` (un millionième de
/// franc) : assez pour couvrir l'arrondi des flottants dans n'importe
/// quel ordre d'addition, trop peu pour se voir sur une quantité.
pub fn parts_au_franc(montant: i64, quantite: f64) -> Vec<(f64, i64)> {
    const MARGE: f64 = 1e-6;
    let cible = montant as f64;
    if quantite <= 0.0 {
        return vec![(quantite, montant)];
    }
    let rond = (cible / quantite).round();
    if rond * quantite == cible {
        return vec![(quantite, rond as i64)];
    }
    // A un millionieme d'unite pres, c'est la meme quantite : pas de part
    // de « 0,0001 kg » pour une fraction de franc.
    if rond > 0.0 && (cible / rond - quantite).abs() <= 1e-6 {
        return vec![((cible + MARGE) / rond, rond as i64)];
    }
    let bas = (cible / quantite).floor();
    let hautes = cible - bas * quantite;
    let basses = quantite - hautes;
    let entier = |x: f64| x.fract() == 0.0;
    let justes = entier(hautes * (bas + 1.0)) && entier(basses * bas) && hautes * (bas + 1.0) + basses * bas == cible;
    let hautes = if justes { hautes } else { hautes + MARGE / (bas + 1.0) };
    vec![(hautes, bas as i64 + 1), (basses, bas as i64)]
}

#[cfg(test)]
mod tests_lot8 {
    use super::*;

    #[test]
    fn une_creance_est_une_vente_ouverte_qui_doit_encore() {
        assert_eq!(creance("creance_ouverte", 10_000, 0), 10_000);
        assert_eq!(creance("partiellement_payee", 10_000, 4_000), 6_000);
        for close in ["annulee", "irrecouvrable", "payee"] {
            assert_eq!(creance(close, 10_000, 0), 0, "{close}");
        }
        assert_eq!(creance("partiellement_payee", 10_000, 9_996), 0, "un résidu");
        assert_eq!(creance("partiellement_payee", 10_000, 12_000), 0, "un trop-perçu");
    }

    #[test]
    fn deux_mille_vis_a_vingt_neuf_mille_cent() {
        assert_eq!(parts_au_franc(29_100, 2000.0), vec![(1100.0, 15), (900.0, 14)]);
        // Le prix entier convient : une seule part, comme avant.
        assert_eq!(parts_au_franc(30_000, 2000.0), vec![(2000.0, 15)]);
        assert_eq!(parts_au_franc(1_013, 1.5), vec![(0.5, 676), (1.0, 675)]);
        // Un tiers de kilo a 3 000 F : une part, pas deux.
        assert_eq!(parts_au_franc(1_000, 0.3333333).len(), 1);
        assert_eq!(parts_au_franc(0, 3.0), vec![(3.0, 0)]);
        // Moins d'un franc l'unite.
        assert_eq!(parts_au_franc(100, 2000.0), vec![(100.0, 1), (1900.0, 0)]);
    }

    #[test]
    fn la_somme_des_parts_vaut_le_montant_quelle_que_soit_la_quantite() {
        // Des quantites a sept decimales aussi : rien n'y boucle.
        for q in [
            0.001, 0.07, 0.333, 0.3333333, 0.57, 0.7, 1.0, 1.3333333, 1.5, 1.9999999, 2.0000001, 3.0, 7.0, 12.75, 19.99, 2000.0,
            123_456.0,
        ] {
            for montant in [1, 7, 57, 99, 100, 101, 1_013, 29_100, 34_338, 9_999_999] {
                let parts = parts_au_franc(montant, q);
                let somme: f64 = parts.iter().map(|(q, p)| *p as f64 * q).sum();
                assert_eq!(somme as i64, montant, "tronqué : {montant} pour {q} : {parts:?}");
                assert_eq!(somme.round() as i64, montant, "arrondi : {montant} pour {q}");
                let quantite: f64 = parts.iter().map(|p| p.0).sum();
                assert!((quantite - q).abs() <= 1.1e-6, "{montant} pour {q} : {parts:?}");
                // Dans l'autre ordre aussi.
                let envers: f64 = parts.iter().rev().map(|(q, p)| *p as f64 * q).sum();
                assert_eq!(envers as i64, montant, "{montant} pour {q}");
                assert!(parts.iter().all(|p| p.0 > 0.0), "{montant} pour {q} : {parts:?}");
            }
        }
    }
}

/// Le statut d'une vente irrécouvrable après un règlement exceptionnel :
/// `payee` si tout est rentré, sinon elle RESTE irrécouvrable — le
/// reste est toujours sorti des comptes, et un autre règlement
/// exceptionnel pourra le rattraper.
pub fn statut_apres_recouvrement(total: i64, montant_paye: i64) -> &'static str {
    if reste_exigible(total, montant_paye) == 0 { "payee" } else { "irrecouvrable" }
}

#[cfg(test)]
mod tests_recouvrement {
    use super::*;

    #[test]
    fn une_creance_ordinaire_se_regle_une_irrecouvrable_non() {
        assert!(peut_regler("creance_ouverte").is_ok());
        assert!(peut_regler("partiellement_payee").is_ok());
        let e = peut_regler("irrecouvrable").unwrap_err();
        assert!(e.contains("exceptionnel"), "{e}");
        assert!(peut_regler("annulee").is_err());
    }

    #[test]
    fn un_recouvrement_partiel_laisse_la_creance_irrecouvrable() {
        assert_eq!(statut_apres_recouvrement(10_000, 4_000), "irrecouvrable");
        assert_eq!(statut_apres_recouvrement(10_000, 10_000), "payee");
        // Le seuil de D41 vaut aussi ici : a 5 F pres, c'est paye.
        assert_eq!(statut_apres_recouvrement(10_000, 9_996), "payee");
    }
}

/// Ce qu'un avoir fournisseur vaut encore.
///
/// Un AVF naît d'un retour de marchandise. Réglé en espèces sur-le-champ
/// (statut `paye`), l'argent est déjà revenu dans le tiroir : il ne
/// vaut plus rien. Sinon (`emis`), c'est un crédit à déduire de la
/// prochaine facture du fournisseur — jamais un impayé. `total_paye` n'y
/// est d'aucune aide : aucun `paiement_fournisseur` ne s'impute sur un
/// avoir, c'est le statut qui dit s'il est clos.
pub fn credit_avoir_fournisseur(statut: &str, montant: i64) -> i64 {
    if statut == "paye" || statut == "annule" { 0 } else { montant }
}

#[cfg(test)]
mod tests_avoir_fournisseur {
    use super::*;

    #[test]
    fn un_avf_rembourse_ne_vaut_plus_rien_un_avf_emis_est_un_credit() {
        assert_eq!(credit_avoir_fournisseur("paye", 5_000), 0);
        assert_eq!(credit_avoir_fournisseur("annule", 5_000), 0);
        assert_eq!(credit_avoir_fournisseur("emis", 5_000), 5_000);
    }
}

/// Ce qu'un retour rend au client, et sous quelle forme (D15).
///
/// Le client a payé sa vente avec de l'argent, avec un avoir, ou les
/// deux. Un retour ne rend jamais plus que ce qui a été versé, et il
/// rend chaque part sous sa forme : **l'argent revient en argent, un
/// avoir revient en avoir** — jamais un avoir converti en espèces, et
/// jamais un avoir consommé qui disparaît parce que « rien n'a été
/// encaissé » (c'était le trou : payer avec son avoir puis rendre
/// laissait le client sans rien).
///
/// `a_rendre` : la part du retour qui ne s'impute pas sur la dette.
/// `plafond_especes` : argent réellement reçu moins déjà remboursé.
/// `plafond_total` : ce plafond plus les avoirs consommés, moins les
/// avoirs déjà rendus. Rend (espèces, avoir, non attribuable).
pub fn repartir_retour(a_rendre: i64, plafond_especes: i64, plafond_total: i64) -> (i64, i64, i64) {
    let plafond_especes = plafond_especes.max(0);
    let plafond_total = plafond_total.max(0).max(plafond_especes);
    let attribuable = a_rendre.max(0).min(plafond_total);
    let especes = attribuable.min(plafond_especes);
    (especes, attribuable - especes, a_rendre.max(0) - attribuable)
}

/// Ou va la valeur d'un echange (D75).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartageEchange {
    /// Ce qui passe sur la nouvelle vente : argent, puis avoir.
    pub reporte_argent: i64,
    pub reporte_avoir: i64,
    /// Ce qui revient au client.
    pub rendu_argent: i64,
    pub rendu_avoir: i64,
    /// Ce que le client paie en plus, l'article pris etant plus cher.
    pub complement: i64,
    /// Ce qu'il doit sur la nouvelle vente : la dette que l'article rendu
    /// avait, elle le suit.
    pub du: i64,
}

/// `rendu` : la valeur des articles rendus ; `pris` : celle des articles
/// pris ; `argent` et `avoir` : ce que le client avait verse des premiers,
/// dette deduite. L'avoir se reporte d'abord : ce qui revient au client lui
/// revient en argent tant qu'il en avait verse.
pub fn partager_echange(rendu: i64, pris: i64, argent: i64, avoir: i64) -> PartageEchange {
    let complement = (pris - rendu).max(0);
    let a_couvrir = pris - complement;
    let reporte = a_couvrir.min(argent + avoir);
    let reporte_avoir = avoir.min(reporte);
    let reporte_argent = reporte - reporte_avoir;
    PartageEchange {
        reporte_argent,
        reporte_avoir,
        rendu_argent: argent - reporte_argent,
        rendu_avoir: avoir - reporte_avoir,
        complement,
        du: a_couvrir - reporte,
    }
}

#[cfg(test)]
mod tests_partage_echange {
    use super::*;

    fn p(reporte_argent: i64, reporte_avoir: i64, rendu_argent: i64, rendu_avoir: i64, complement: i64, du: i64) -> PartageEchange {
        PartageEchange { reporte_argent, reporte_avoir, rendu_argent, rendu_avoir, complement, du }
    }

    #[test]
    fn un_report_ne_vaut_que_ce_qui_a_ete_paye() {
        assert_eq!(report_effectif(800, 0, 0, 0), (800, 0), "rien n'a bouge");
        assert_eq!(report_effectif(800, 0, 500, 900), (800, 0), "la premiere vente a encore de quoi");
        assert_eq!(report_effectif(800, 0, -800, -800), (0, 0), "cheque rejete");
        assert_eq!(report_effectif(800, 400, -300, -300), (500, 400));
        assert_eq!(report_effectif(800, 0, -800, 0), (0, 800), "paye par un avoir, au fond");
        assert_eq!(report_effectif(0, 400, 0, -500), (0, 0));
    }

    #[test]
    fn chaque_franc_va_quelque_part() {
        // Chemise payee 10 000, pantalon 12 000, puis 7 000.
        assert_eq!(partager_echange(10_000, 12_000, 10_000, 0), p(10_000, 0, 0, 0, 2_000, 0));
        assert_eq!(partager_echange(10_000, 7_000, 10_000, 0), p(7_000, 0, 3_000, 0, 0, 0));
        // Jamais payee : il doit le pantalon, moins ce qu'il ajoute.
        assert_eq!(partager_echange(10_000, 12_000, 0, 0), p(0, 0, 0, 0, 2_000, 10_000));
        assert_eq!(partager_echange(10_000, 7_000, 0, 0), p(0, 0, 0, 0, 0, 7_000));
        // Payee 4 000 sur 10 000.
        assert_eq!(partager_echange(10_000, 7_000, 4_000, 0), p(4_000, 0, 0, 0, 0, 3_000));
        // Payee moitie avoir : l'avoir passe d'abord, l'argent revient.
        assert_eq!(partager_echange(10_000, 7_000, 5_000, 5_000), p(2_000, 5_000, 3_000, 0, 0, 0));
        assert_eq!(partager_echange(10_000, 3_000, 5_000, 5_000), p(0, 3_000, 5_000, 2_000, 0, 0));
    }
}

/// `total` reparti au prorata des `poids`, au franc pres : la derniere
/// part prend le reste, la somme vaut toujours `total`. Sans poids (ou
/// tous nuls), parts egales.
///
/// Sert a l'avoir d'un echange de plusieurs articles : le reliquat se
/// porte sur la piece AVC article par article, chacun pour sa part.
pub fn repartir_au_prorata(total: i64, poids: &[i64]) -> Vec<i64> {
    if poids.is_empty() {
        return Vec::new();
    }
    let somme: i64 = poids.iter().map(|p| p.max(&0)).sum();
    let n = poids.len();
    let mut parts = Vec::with_capacity(n);
    let mut deja = 0;
    for (i, p) in poids.iter().enumerate() {
        let part = if i + 1 == n {
            total - deja
        } else if somme > 0 {
            ((total as f64) * (*p.max(&0) as f64) / (somme as f64)).round() as i64
        } else {
            total / n as i64
        };
        deja += part;
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests_prorata {
    use super::repartir_au_prorata;

    #[test]
    fn la_somme_tombe_juste_et_la_derniere_prend_le_reste() {
        assert_eq!(repartir_au_prorata(1_000, &[1, 1, 1]), vec![333, 333, 334]);
        assert_eq!(repartir_au_prorata(3_000, &[4_000, 2_000]), vec![2_000, 1_000]);
        assert_eq!(repartir_au_prorata(500, &[0, 0]), vec![250, 250]);
        assert_eq!(repartir_au_prorata(7, &[]), Vec::<i64>::new());
        assert_eq!(repartir_au_prorata(7, &[10]), vec![7]);
    }
}

#[cfg(test)]
mod tests_retour {
    use super::*;

    #[test]
    fn l_argent_revient_en_argent_et_l_avoir_en_avoir() {
        // Payé 800 en espèces : tout revient en espèces.
        assert_eq!(repartir_retour(800, 800, 800), (800, 0, 0));
        // Payé avec un avoir de 800 : rien en caisse, l'avoir revient.
        assert_eq!(repartir_retour(800, 0, 800), (0, 800, 0));
        // 500 en espèces + 300 d'avoir, retour de 800 : 500 et 300.
        assert_eq!(repartir_retour(800, 500, 800), (500, 300, 0));
        // Retour partiel de 200 sur le même : les espèces d'abord.
        assert_eq!(repartir_retour(200, 500, 800), (200, 0, 0));
        // Plus que versé : le surplus est signalé, pas rendu.
        assert_eq!(repartir_retour(1_000, 500, 800), (500, 300, 200));
        // Rien à rendre (le retour a éteint la dette).
        assert_eq!(repartir_retour(0, 500, 800), (0, 0, 0));
    }
}

/// Écart entre prix de référence et prix pratiqué.
/// Positif = remise accordée. Négatif = hausse (ignorée, cf. §7).
pub fn ecart_prix(prix_reference: i64, prix_pratique: i64) -> i64 {
    prix_reference - prix_pratique
}

// =====================================================================
//  TESTS
// =====================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn montant_ligne_arrondit_au_franc() {
        assert_eq!(montant_ligne(800, 2.5), 2000);
        assert_eq!(montant_ligne(333, 3.0), 999);
        // 1200 × 0.333 = 399.6 -> 400
        assert_eq!(montant_ligne(1200, 0.333), 400);
    }

    #[test]
    fn total_vente_somme_les_lignes() {
        assert_eq!(total_vente(&[2000, 3500, 500]), 6000);
        assert_eq!(total_vente(&[]), 0);
    }

    #[test]
    fn reste_du_deduit_les_paiements() {
        assert_eq!(reste_du(10_000, &[4_000, 1_000]), 5_000);
        assert_eq!(reste_du(10_000, &[]), 10_000);
        assert_eq!(reste_du(10_000, &[10_000]), 0);
    }

    #[test]
    fn statut_vente_prend_le_montant_paye() {
        // Vente entièrement réglée.
        assert_eq!(statut_vente(10_000, 10_000), StatutVente::Payee);
        // Surpaiement : reste payée.
        assert_eq!(statut_vente(10_000, 12_000), StatutVente::Payee);
        // Acompte.
        assert_eq!(statut_vente(10_000, 4_000), StatutVente::PartiellementPayee);
        // Rien encaissé.
        assert_eq!(statut_vente(10_000, 0), StatutVente::CreanceOuverte);
    }

    #[test]
    fn statut_vente_depuis_reste_ne_sinverse_pas() {
        // Reste 0 = tout payé.
        assert_eq!(statut_vente_depuis_reste(10_000, 0), StatutVente::Payee);
        // Reste = total = rien payé.
        assert_eq!(
            statut_vente_depuis_reste(10_000, 10_000),
            StatutVente::CreanceOuverte
        );
        // Reste partiel.
        assert_eq!(
            statut_vente_depuis_reste(10_000, 6_000),
            StatutVente::PartiellementPayee
        );
    }

    #[test]
    fn seuil_absorbe_les_residus_darrondi() {
        // Le cas qui motive le seuil : 1 F de troncature (D31).
        assert_eq!(reste_exigible(10_000, 9_999), 0);
        assert_eq!(reste_exigible(10_000, 9_995), 0);
        assert_eq!(statut_vente(10_000, 9_997), StatutVente::Payee);
    }

    #[test]
    fn seuil_ne_solde_jamais_un_impaye_reel() {
        // 6 F reste exigible : le seuil ne mord pas au-dela.
        assert_eq!(reste_exigible(10_000, 9_994), 6);
        assert_eq!(statut_vente(10_000, 9_994), StatutVente::PartiellementPayee);
        assert_eq!(reste_exigible(10_000, 0), 10_000);
        assert_eq!(statut_vente(10_000, 0), StatutVente::CreanceOuverte);
    }

    #[test]
    fn seuil_couvre_le_trop_percu() {
        // Reste negatif : deja absorbe, pas d'exigible negatif.
        assert_eq!(reste_exigible(10_000, 12_000), 0);
        assert_eq!(statut_vente(10_000, 12_000), StatutVente::Payee);
    }

    #[test]
    fn petite_vente_impayee_reste_une_creance() {
        // Sans encaissement, pas de residu : le seuil ne doit pas
        // solder une vente de 3 F dont rien n'est entre en caisse.
        assert_eq!(reste_exigible(3, 0), 3);
        assert_eq!(statut_vente(3, 0), StatutVente::CreanceOuverte);
        // Mais 3 F payes sur 5 laissent bien un residu absorbable.
        assert_eq!(reste_exigible(5, 3), 0);
    }

    #[test]
    fn ecart_prix_positif_si_remise() {
        assert_eq!(ecart_prix(800, 750), 50);
        assert_eq!(ecart_prix(800, 800), 0);
        assert!(ecart_prix(800, 900) < 0);
    }

    // ---- Repartition d'un reglement fournisseur global ----

    // ---- Effet caisse d'une annulation de reglement ----

    #[test]
    fn remboursement_sort_toujours_de_la_caisse() {
        // L'argent est rendu au client : il quitte le tiroir, que le
        // paiement date d'aujourd'hui ou du mois dernier.
        assert_eq!(effet_caisse_annulation(true, true, true), EffetCaisse::ContrePassation);
        assert_eq!(effet_caisse_annulation(true, false, true), EffetCaisse::ContrePassation);
    }

    #[test]
    fn erreur_de_saisie_sur_session_ouverte_corrige_le_tiroir() {
        // La ligne fantome est dans la caisse encore ouverte : elle y
        // gonfle le solde theorique, il faut la neutraliser.
        assert_eq!(effet_caisse_annulation(false, true, true), EffetCaisse::ContrePassation);
    }

    #[test]
    fn erreur_de_saisie_sur_session_close_ne_touche_rien() {
        // Le tiroir a ete compte ce soir-la : l'ecart a deja absorbe la
        // ligne fantome. Poster une sortie aujourd'hui creerait un
        // manque qui n'existe pas.
        assert_eq!(effet_caisse_annulation(false, false, true), EffetCaisse::Aucun);
    }

    #[test]
    fn un_avoir_ne_touche_jamais_le_tiroir() {
        // Regle par avoir : aucun franc n'est entre, aucun ne sort.
        for remb in [true, false] {
            for session in [true, false] {
                assert_eq!(
                    effet_caisse_annulation(remb, session, false),
                    EffetCaisse::Aucun,
                );
            }
        }
    }

    #[test]
    fn repartition_solde_la_plus_ancienne_d_abord() {
        let f = [("A", 10_000), ("B", 5_000)];
        assert_eq!(
            repartir_reglement(12_000, &f),
            vec![(Some("A"), 10_000), (Some("B"), 2_000)]
        );
    }

    #[test]
    fn repartition_partielle_ne_touche_pas_la_suivante() {
        let f = [("A", 10_000), ("B", 5_000)];
        assert_eq!(repartir_reglement(4_000, &f), vec![(Some("A"), 4_000)]);
    }

    #[test]
    fn repartition_surplus_reste_non_impute() {
        // Le patron paie plus qu'il ne doit : l'argent est sorti du
        // tiroir, il doit rester enregistre comme avance.
        let f = [("A", 3_000)];
        assert_eq!(
            repartir_reglement(5_000, &f),
            vec![(Some("A"), 3_000), (None, 2_000)]
        );
    }

    #[test]
    fn repartition_saute_les_factures_soldees() {
        // Une facture au reste nul ne doit rien prendre, sinon le
        // reglement n'atteint jamais celle qui est reellement due.
        let f = [("A", 0), ("B", 7_000)];
        assert_eq!(repartir_reglement(7_000, &f), vec![(Some("B"), 7_000)]);
    }

    #[test]
    fn repartition_sans_facture_ouverte() {
        let f: [(&str, i64); 0] = [];
        assert_eq!(repartir_reglement(9_000, &f), vec![(None, 9_000)]);
    }

    #[test]
    fn repartition_conserve_le_montant_total() {
        // Invariant : on n'invente ni ne perd un franc.
        let f = [("A", 1_234), ("B", 4_321), ("C", 999)];
        for m in [0, 1, 500, 1_234, 5_555, 6_554, 10_000] {
            let somme: i64 = repartir_reglement(m, &f).iter().map(|(_, p)| p).sum();
            assert_eq!(somme, m, "montant {m} mal reparti");
        }
    }
}