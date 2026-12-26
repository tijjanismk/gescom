//! D72 (propose) : Gescom simplifie, sur les deux moteurs.
//!
//! Un dossier simplifie n'a ni TVA, ni avoir client, ni devis ; un dossier
//! complet a cote ne change en rien. Apres chaque geste : stock, caisse,
//! creance, et ZERO ligne dans la table des avoirs.
//!
//!   cargo test -p gescom-noyau --test simplifie_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test simplifie_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::coeur::edition::Edition;
use gescom_noyau::parametres;
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{assistant, avoirs, catalogue, cheques, dossiers, edition, menu, pieces};
use serde_json::Value;

fn regler(base: &mut Base, mot: &str) {
    let cle = format!("edition:{}", base.dossier());
    base.executer(
        "INSERT INTO config_app (cle, valeur) VALUES (?1, ?2) ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
        &parametres![cle, mot],
    )
    .unwrap();
}

/// Une boutique de demonstration, simplifiee, caisse ouverte.
fn boutique() -> Base {
    let mut base = base_avec_demo();
    regler(&mut base, "simplifie");
    ouvrir_caisse(&mut base);
    base
}

struct Vente {
    id: String,
    ligne: String,
    prix: i64,
}

fn tenter(base: &mut Base, quantite: f64, verse: i64, avoir: Option<i64>, tva: Option<f64>) -> Result<Value, String> {
    let depot = depot_defaut(base);
    let sucre = article_unite(base, "Sucre");
    let client = client_reel(base);
    let total = (sucre.3 as f64 * quantite).round() as i64;
    let l = ParamsLigneInput {
        article_id: sucre.0.clone(),
        unite_vente_id: sucre.1.clone(),
        depot_source_id: depot.clone(),
        source_approvisionnement: "stock".into(),
        quantite,
        facteur: sucre.2,
        prix_reference: sucre.3,
        prix_pratique: sucre.3,
        taux_tva: tva,
        a_decouvert: None,
    };
    argent::creer_vente_sur_base(
        base, client, depot, if verse >= total { "comptant" } else { "credit" }.into(), vec![l], None,
        (verse > 0).then_some(verse), (verse > 0).then(|| "especes".to_string()), avoir,
    )
}

fn vendre(base: &mut Base, quantite: f64, verse: i64) -> Vente {
    let id = tenter(base, quantite, verse, None, None).expect("vente")["vente_id"].as_str().unwrap().to_string();
    let dossier = base.dossier().to_string();
    let ligne = base
        .lire_une("SELECT id FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2", &parametres![id.clone(), dossier], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    Vente { id, ligne, prix: article_unite(base, "Sucre").3 }
}

fn rendre(base: &mut Base, v: &Vente, quantite: f64, mode: &str, pris: Vec<ArticlePris>, reliquat: Option<&str>) -> Result<Value, String> {
    retours::enregistrer_retour_groupe_sur_base(
        base, v.id.clone(), vec![ArticleRendu { ligne_vente_id: v.ligne.clone(), quantite }], mode.into(),
        Some("especes".into()), pris, reliquat.map(str::to_string), Some("especes".into()),
    )
}

fn nb_avoirs(base: &mut Base) -> i64 {
    compter(base, "SELECT CAST(COUNT(*) AS BIGINT) FROM avoir", &[])
        + compter(base, "SELECT CAST(COUNT(*) AS BIGINT) FROM piece_commerciale WHERE type_piece = 'avoir_client'", &[])
}

fn tiroir(base: &mut Base) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT)
         FROM mouvement_caisse WHERE moyen = 'especes'",
        &[],
    )
}

fn statut(base: &mut Base, v: &Vente) -> String {
    base.lire_une("SELECT statut FROM vente WHERE id = ?1", &parametres![v.id.clone()], |r| r.get::<String>(0)).unwrap().unwrap()
}

#[test]
fn un_retour_eteint_la_dette_puis_rend_l_argent_sans_jamais_d_avoir() {
    let mut base = boutique();
    let prix = article_unite(&mut base, "Sucre").3;
    // Payee : l'argent sort.
    let v = vendre(&mut base, 4.0, 4 * prix);
    let t = tiroir(&mut base);
    rendre(&mut base, &v, 1.0, "remboursement", vec![], None).unwrap();
    assert_eq!(tiroir(&mut base), t - prix);
    // A credit : la dette baisse, rien ne sort.
    let c = vendre(&mut base, 3.0, 0);
    let t = tiroir(&mut base);
    let r = rendre(&mut base, &c, 1.0, "remboursement", vec![], None).unwrap();
    assert_eq!((r["part_creance"].as_i64(), r["part_especes"].as_i64()), (Some(prix), Some(0)));
    assert_eq!((tiroir(&mut base), statut(&mut base, &c).as_str()), (t, "partiellement_payee"));
    // Payee en partie, tout revient : la dette, puis le verse, pas plus.
    let p = vendre(&mut base, 4.0, prix);
    // La fenetre l'annonce avant de confirmer.
    let dit = retours::lire_argent_du_retour_sur(&mut base, p.id.clone()).unwrap();
    assert_eq!((dit["reste_du"].as_i64(), dit["rendable"].as_i64()), (Some(3 * prix), Some(prix)));
    assert!(retours::lire_argent_du_retour_sur(&mut base, "inconnue".into()).is_err());
    let t = tiroir(&mut base);
    rendre(&mut base, &p, 4.0, "remboursement", vec![], None).unwrap();
    assert_eq!(tiroir(&mut base), t - prix, "seul le versé est rendu");
    assert_eq!(nb_avoirs(&mut base), 0);
}

#[test]
fn garder_un_avoir_est_refuse_par_toutes_les_portes() {
    let mut base = boutique();
    let prix = article_unite(&mut base, "Sucre").3;
    let riz = article_unite(&mut base, "Riz local");
    let v = vendre(&mut base, 4.0, 4 * prix);
    let (t, s) = (tiroir(&mut base), statut(&mut base, &v));
    let pris = || vec![ArticlePris { article_id: riz.0.clone(), unite_vente_id: riz.1.clone(), quantite: 0.1 }];

    let refus = [
        rendre(&mut base, &v, 1.0, "avoir_conserve", vec![], None).unwrap_err(),
        rendre(&mut base, &v, 1.0, "echange", pris(), Some("avoir")).unwrap_err(),
        retours::enregistrer_retour_sur_base(
            &mut base, v.id.clone(), v.ligne.clone(), 1.0, "avoir_conserve".into(), None, None, None, None, None, None,
        )
        .unwrap_err(),
        tenter(&mut base, 1.0, 0, Some(100), None).unwrap_err(),
    ];
    let client = client_reel(&mut base);
    let accorde = avoirs::accorder_avoir_client_sur_base(&mut base, client.clone(), 500, "geste".into(), None).unwrap_err();
    let applique = avoirs::appliquer_avoir_vente_sur_base(&mut base, v.id.clone(), client, 100).unwrap_err();
    let annule = pieces::annuler_facture_par_avoir_sur_base(&mut base, "peu-importe".into(), None, None, None);
    for e in refus.iter().chain([&accorde, &applique]) {
        assert!(e.contains("simplifié"), "{e}");
    }
    assert!(annule.is_err());
    assert_eq!((nb_avoirs(&mut base), tiroir(&mut base), statut(&mut base, &v)), (0, t, s));
    assert_eq!(compter(&mut base, "SELECT CAST(COUNT(*) AS BIGINT) FROM retour", &[]), 0, "aucun retour à moitié");
}

/// L'echange reste (« Oui, garder l'échange ») : la difference se paie ou se
/// rend en argent, meme quand l'ecran oublie de le dire.
#[test]
fn un_echange_rend_la_difference_en_argent() {
    let mut base = boutique();
    let prix = article_unite(&mut base, "Sucre").3;
    let riz = article_unite(&mut base, "Riz local");
    let v = vendre(&mut base, 4.0, 4 * prix);
    let pris = |q: f64| vec![ArticlePris { article_id: riz.0.clone(), unite_vente_id: riz.1.clone(), quantite: q }];
    for mode in [None, Some("remboursement")] {
        let t = tiroir(&mut base);
        let r = rendre(&mut base, &v, 1.0, "echange", pris(0.1), mode).unwrap();
        let reliquat = r["reliquat"].as_i64().unwrap();
        assert!(reliquat > 0, "{r}");
        assert_eq!(tiroir(&mut base), t - reliquat, "rendu en argent ({mode:?})");
    }
    let t = tiroir(&mut base);
    let r = rendre(&mut base, &v, 1.0, "echange", pris(5.0), None).unwrap();
    assert_eq!(tiroir(&mut base), t - r["reliquat"].as_i64().unwrap(), "le client paie le complément");
    assert_eq!(nb_avoirs(&mut base), 0);
}

/// Une vente payee par cheque (et `especes` en billets) ; rend la vente, le cheque.
fn vendre_par_cheque(base: &mut Base, quantite: f64, especes: i64) -> (Vente, String) {
    let v = vendre(base, quantite, especes);
    let montant = (v.prix as f64 * quantite).round() as i64 - especes;
    gescom_noyau::creances::regler_creance_sur_base(base, v.id.clone(), montant, "cheque".into(), None).unwrap();
    let ch = cheques::enregistrer_cheque_sur_base(
        base, None, Some(v.id.clone()), format!("CH{quantite}{especes}"), "BDM".into(), None, montant, None, None,
    )
    .unwrap();
    (v, ch)
}

fn rendre_le_cheque(base: &mut Base, v: &Vente, quantite: f64) -> Result<Value, String> {
    retours::enregistrer_retour_et_cheque_sur_base(
        base, None, v.id.clone(), vec![ArticleRendu { ligne_vente_id: v.ligne.clone(), quantite }],
        "remboursement".into(), Some("especes".into()), vec![], None, None, true,
    )
}

fn livre_cheque(base: &mut Base) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT)
         FROM mouvement_caisse WHERE moyen = 'cheque'",
        &[],
    )
}

/// « Oui, on rend le chèque » (le proprietaire, 26/12/2026).
#[test]
fn un_cheque_pas_encore_encaisse_se_rend_et_ne_sort_pas_en_billets() {
    let mut base = boutique();
    let depot = depot_defaut(&mut base);
    let sucre = article_unite(&mut base, "Sucre").0;
    let (v, _) = vendre_par_cheque(&mut base, 4.0, 0);
    let (t, s, l) = (tiroir(&mut base), stock(&mut base, &sucre, &depot), livre_cheque(&mut base));
    let dit = retours::lire_argent_du_retour_sur(&mut base, v.id.clone()).unwrap();
    assert_eq!((dit["rendable"].as_i64(), dit["cheques"][0]["empeche"].is_null()), (Some(0), true));

    // Des billets : refuse, en tout comme en partie, et rien ne bouge.
    for q in [4.0, 1.0] {
        assert!(rendre(&mut base, &v, q, "remboursement", vec![], None).unwrap_err().contains("CHEQUE_NON_ENCAISSE"));
    }
    // Le cheque contre une partie seulement de la marchandise : refuse aussi.
    assert!(rendre_le_cheque(&mut base, &v, 1.0).unwrap_err().contains("toute la marchandise"));
    assert_eq!((tiroir(&mut base), stock(&mut base, &sucre, &depot), livre_cheque(&mut base)), (t, s, l));
    assert_eq!(statut(&mut base, &v), "payee");

    // Tout revient : le cheque est rendu, aucun billet ne sort.
    rendre_le_cheque(&mut base, &v, 4.0).unwrap();
    assert_eq!(tiroir(&mut base), t, "aucun billet");
    assert_eq!(livre_cheque(&mut base), l - 4 * v.prix, "le chèque a quitté la caisse");
    assert_eq!(stock(&mut base, &sucre, &depot), s + 4.0);
    assert_eq!(statut(&mut base, &v), "payee", "le client ne doit plus rien");
    assert!(cheques::en_attente_sur(&mut base, &v.id).unwrap().is_empty());
}

#[test]
fn moitie_especes_moitie_cheque_chaque_part_revient_sous_sa_forme() {
    let mut base = boutique();
    let prix = article_unite(&mut base, "Sucre").3;
    let (v, _) = vendre_par_cheque(&mut base, 4.0, 2 * prix);
    let t = tiroir(&mut base);
    rendre(&mut base, &v, 1.0, "remboursement", vec![], None).expect("les espèces versées se rendent");
    assert_eq!(tiroir(&mut base), t - prix);
    rendre_le_cheque(&mut base, &v, 3.0).unwrap();
    assert_eq!(tiroir(&mut base), t - 2 * prix, "les espèces, pas plus");
    assert_eq!(livre_cheque(&mut base), 0);
}

#[test]
fn un_cheque_depose_ne_se_rend_pas_un_cheque_encaisse_se_rembourse() {
    let mut base = boutique();
    let (v, ch) = vendre_par_cheque(&mut base, 2.0, 0);
    let changer = |base: &mut Base, s: &str| cheques::changer_statut_cheque_sur_base(base, ch.clone(), s.into(), None).unwrap();
    changer(&mut base, "depose");
    assert!(rendre_le_cheque(&mut base, &v, 2.0).unwrap_err().contains("déposé à la banque"));
    assert!(rendre(&mut base, &v, 2.0, "remboursement", vec![], None).is_err());
    changer(&mut base, "encaisse");
    let t = tiroir(&mut base);
    rendre(&mut base, &v, 2.0, "remboursement", vec![], None).unwrap();
    assert_eq!(tiroir(&mut base), t - 2 * v.prix, "la banque a payé : on rembourse");
}

/// Le papier d'une facture rendue le dit, en simplifie seulement.
#[test]
fn une_facture_remboursee_ne_se_reimprime_pas_comme_payee() {
    let mut base = boutique();
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 4.0, 4 * prix);
    let client = client_reel(&mut base);
    argent::creer_facture_depuis_vente_sur_base(&mut base, v.id.clone(), client, "comptant".into(), None).unwrap();
    let piece: String = base
        .lire_une("SELECT piece_id FROM vente WHERE id = ?1", &parametres![v.id.clone()], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    let papier = |base: &mut Base| pieces::lire_donnees_piece_sur_base(base, piece.clone()).unwrap()["totaux"]["retour"].clone();
    assert!(papier(&mut base).is_null(), "rien n'est revenu : rien à dire");
    rendre(&mut base, &v, 1.0, "remboursement", vec![], None).unwrap();
    let r = papier(&mut base);
    assert_eq!((r["rendue"].as_i64(), r["argent"].as_i64(), r["tout"].as_bool()), (Some(prix), Some(prix), Some(false)));
    rendre(&mut base, &v, 3.0, "remboursement", vec![], None).unwrap();
    let r = papier(&mut base);
    assert_eq!((r["rendue"].as_i64(), r["argent"].as_i64(), r["tout"].as_bool()), (Some(4 * prix), Some(4 * prix), Some(true)));
    regler(&mut base, "complet");
    assert!(papier(&mut base).is_null(), "le papier du complet ne change pas");
}

/// Un cheque sans fiche (compte sans le droit des cheques, reponse perdue) :
/// rien ne dit que la banque l'a paye, il ne se change pas en billets.
#[test]
fn un_cheque_jamais_suivi_ne_sort_pas_en_billets() {
    let mut base = boutique();
    let v = vendre(&mut base, 2.0, 0);
    let total = v.prix * 2;
    gescom_noyau::creances::regler_creance_sur_base(&mut base, v.id.clone(), total, "cheque".into(), None).unwrap();
    let avant = tiroir(&mut base);
    let e = rendre(&mut base, &v, 2.0, "remboursement", vec![], None).unwrap_err();
    assert!(e.contains("CHEQUE_NON_ENCAISSE"), "{e}");
    assert!(e.contains("À compléter"), "le message dit ou aller : {e}");
    assert_eq!(tiroir(&mut base), avant, "refuse : rien n'est sorti");
    // On ne rend pas un cheque dont on ne sait pas ou il est.
    assert!(rendre_le_cheque(&mut base, &v, 2.0).unwrap_err().contains("À compléter"));

    // La sortie : l'ecran Cheques le liste, on ajoute son numero, la banque
    // paie, on rembourse.
    let a = cheques::lire_cheques_sur_base(&mut base, None).unwrap()["a_completer"].clone();
    assert_eq!(a.as_array().unwrap().len(), 1, "{a}");
    assert_eq!(a[0]["montant"], total);
    let ch = completer(&mut base, a[0]["paiement_id"].as_str().unwrap(), "077").unwrap();
    assert!(completer(&mut base, a[0]["paiement_id"].as_str().unwrap(), "078").is_err(), "une seule fiche par reglement");
    let l = cheques::lire_cheques_sur_base(&mut base, None).unwrap();
    assert_eq!(l["a_completer"].as_array().unwrap().len(), 0);
    for s in ["depose", "encaisse"] {
        cheques::changer_statut_cheque_sur_base(&mut base, ch.clone(), s.into(), None).unwrap();
    }
    rendre(&mut base, &v, 2.0, "remboursement", vec![], None).unwrap();
    assert_eq!(tiroir(&mut base), avant - total);
    assert_eq!(statut(&mut base, &v), "payee");
}

fn completer(base: &mut Base, paiement: &str, numero: &str) -> Result<String, String> {
    cheques::enregistrer_cheque_sur_base(base, Some(paiement.into()), None, numero.into(), "BDM".into(), None, 1, None, None)
}

/// Une liste perimee annonce plus que le reste du : la fiche prend le
/// montant du reglement ecrit, et le suit.
#[test]
fn la_fiche_suit_le_reglement_meme_quand_l_ecran_se_trompe_de_montant() {
    let mut base = boutique();
    let v = vendre(&mut base, 2.0, 0);
    let total = v.prix * 2;
    gescom_noyau::creances::regler_creance_sur_base(&mut base, v.id.clone(), total - 10, "cheque".into(), None).unwrap();
    cheques::enregistrer_cheque_sur_base(&mut base, None, Some(v.id.clone()), "080".into(), "BDM".into(), None, total, None, None).unwrap();
    let l = cheques::lire_cheques_sur_base(&mut base, None).unwrap();
    assert_eq!((l["cheques"][0]["montant"].as_i64(), l["a_completer"].as_array().unwrap().len()), (Some(total - 10), 0), "{l}");
    // Rien a suivre : refuse, au lieu d'une fiche que rien ne porte.
    assert!(cheques::enregistrer_cheque_sur_base(&mut base, None, Some(v.id.clone()), "081".into(), "BDM".into(), None, 5, None, None).is_err());
}

/// Un cheque de 15 000 F pour deux factures du meme client : deux fiches,
/// un numero. Il ne se rend pas pour une seule des deux.
#[test]
fn un_cheque_peut_payer_deux_factures_du_meme_client() {
    let mut base = boutique();
    let ventes: Vec<Vente> = [2.0, 1.0].iter().map(|q| vendre(&mut base, *q, 0)).collect();
    for (v, q) in ventes.iter().zip([2, 1]) {
        gescom_noyau::creances::regler_creance_sur_base(&mut base, v.id.clone(), v.prix * q, "cheque".into(), None).unwrap();
        cheques::enregistrer_cheque_sur_base(&mut base, None, Some(v.id.clone()), "090".into(), "BDM".into(), None, v.prix * q, None, None).unwrap();
    }
    let e = rendre_le_cheque(&mut base, &ventes[0], 2.0).unwrap_err();
    assert!(e.contains("autre facture"), "{e}");
    let a = retours::lire_argent_du_retour_sur(&mut base, ventes[0].id.clone()).unwrap();
    assert!(a["cheques"][0]["empeche"].as_str().unwrap().contains("autre facture"), "{a}");
    // La meme facture deux fois, ou un dossier complet : double saisie.
    regler(&mut base, "complet");
    assert!(cheques::enregistrer_cheque_sur_base(&mut base, None, Some(ventes[1].id.clone()), "090".into(), "BDM".into(), None, 5, None, None)
        .unwrap_err()
        .contains("déjà enregistré"));
    assert_eq!(cheques::lire_cheques_sur_base(&mut base, None).unwrap()["a_completer"].as_array().unwrap().len(), 0);
}

/// La reponse nomme le cheque a remettre, aussi quand elle est relue apres
/// une coupure ; la facture ne revient pas dans les impayes ; l'ecran
/// Cheques ne dit pas « rejete » d'un cheque que la banque n'a pas refuse.
#[test]
fn le_cheque_rendu_est_nomme_jusqu_au_second_envoi() {
    let mut base = boutique();
    let (v, _) = vendre_par_cheque(&mut base, 2.0, 0);
    let geste = |base: &mut Base| {
        retours::enregistrer_retour_et_cheque_sur_base(
            base, Some("6f1d2c3b-4a59-4e6f-8b7a-0c1d2e3f4a5b".into()), v.id.clone(), vec![ArticleRendu { ligne_vente_id: v.ligne.clone(), quantite: 2.0 }],
            "remboursement".into(), Some("especes".into()), vec![], None, None, true,
        )
        .unwrap()
    };
    let premier = geste(&mut base);
    let relu = geste(&mut base);
    assert_eq!(relu["deja_enregistree"], true);
    for r in [&premier, &relu] {
        assert_eq!(r["cheques_rendus"][0]["numero"], "CH20", "{r}");
        assert_eq!(r["cheques_rendus"][0]["montant"], v.prix * 2, "{r}");
        assert_eq!(r["cheques_rendus"].as_array().unwrap().len(), 1);
    }
    assert_eq!(
        compter(&mut base, "SELECT COUNT(*) FROM piece_commerciale WHERE type_piece = 'facture' AND statut <> 'paye'", &[]),
        0,
        "une facture soldee n'est pas un impaye",
    );
    let liste = cheques::lire_cheques_sur_base(&mut base, None).unwrap();
    assert!(liste.to_string().contains("\"rendu_au_client\":true"), "{liste}");
}

/// Un taux importe dormirait sans ecran pour le voir.
#[test]
fn l_import_ne_pose_aucune_tva() {
    let mut base = boutique();
    gescom_noyau::catalogue_csv::importer_articles_csv_sur_base(
        &mut base, "Nom;Categorie;Unite;Prix;Prix achat;TVA %\nHuile;Alimentaire;L;1500;1200;18\nSavon;Alimentaire;L;500;400;exonéré".into(), None, true, false,
    )
    .unwrap();
    assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM article WHERE nom IN ('Huile', 'Savon')", &[]), 2, "une TVA illisible n'arrete pas l'article");
    assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM article WHERE taux_tva_defaut > 0", &[]), 0);
}

/// Le complet garde son comportement : la regle est au simplifie.
#[test]
fn le_complet_rembourse_comme_avant() {
    let mut base = boutique();
    regler(&mut base, "complet");
    let (v, _) = vendre_par_cheque(&mut base, 2.0, 0);
    let t = tiroir(&mut base);
    rendre(&mut base, &v, 1.0, "remboursement", vec![], None).unwrap();
    assert_eq!(tiroir(&mut base), t - v.prix);
    rendre(&mut base, &v, 1.0, "avoir_conserve", vec![], None).unwrap();
    assert_eq!(nb_avoirs(&mut base), 2, "un avoir et sa pièce");
}

#[test]
fn la_tva_est_coupee_et_la_vraie_reponse_revient_au_complet() {
    let mut base = boutique();
    let cle = format!("tva_par_defaut:{}", base.dossier());
    base.executer("INSERT INTO config_app (cle, valeur) VALUES (?1, '18') ON CONFLICT (cle) DO UPDATE SET valeur = '18'", &parametres![cle.clone()]).unwrap();
    base.executer("UPDATE article SET taux_tva_defaut = 0.18 WHERE nom = 'Sucre'", &[]).unwrap();

    let articles = serde_json::to_value(catalogue::lire_articles_avec_unites_sur(&mut base, true, None).unwrap()).unwrap();
    let sucre = articles.as_array().unwrap().iter().find(|a| a["nom"] == "Sucre").unwrap();
    assert_eq!(sucre["taux_tva_defaut"], 0.0, "l'écran ne voit aucun taux");
    vendre(&mut base, 2.0, 0);
    assert_eq!(compter(&mut base, "SELECT CAST(COALESCE(SUM(montant_tva), 0) AS BIGINT) FROM ligne_vente", &[]), 0);
    assert!(tenter(&mut base, 1.0, 0, None, Some(0.18)).is_err(), "un taux tapé à la main ne passe pas");

    // Enregistrer le fond de caisse renvoie le taux lu (0) : il n'ecrase rien.
    assistant::definir_reglages_dossier_sur(&mut base, 0, 25_000, None).unwrap();
    assert_eq!(assistant::fond_habituel_sur(&mut base), 25_000);
    assert_eq!(assistant::tva_boutique_sur(&mut base), Some(0));
    regler(&mut base, "complet");
    assert_eq!(assistant::tva_boutique_sur(&mut base), Some(18), "la réponse d'avant est intacte");
}

/// Deux societes dans la meme base, servies tour a tour.
#[test]
fn deux_dossiers_deux_editions_ne_se_melangent_pas() {
    let mut base = boutique();
    let premier = base.dossier().to_string();
    let autre = dossiers::creer_dossier_sur(&mut base, "DEUX".into(), "Boutique Deux".into(), None, None).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    base.choisir_dossier(&autre).unwrap();
    assert_eq!(edition::lire_sur(&mut base), Ok(Edition::Simplifie), "une société de plus garde l'édition");
    regler(&mut base, "complet");
    for _ in 0..2 {
        base.choisir_dossier(&premier).unwrap();
        assert!(edition::refus_sur(&mut base, "creer_piece").unwrap().contains("simplifié"));
        assert_eq!(edition::refus_sur(&mut base, "creer_vente"), None);
        assert_eq!(menu::lire_menu_sur(&mut base).unwrap()["edition"], "simplifie");
        base.choisir_dossier(&autre).unwrap();
        assert_eq!(edition::refus_sur(&mut base, "creer_piece"), None);
        assert_eq!(menu::lire_menu_sur(&mut base).unwrap()["edition"], "complet");
    }
    // Un reglage abime ferme la porte au lieu de l'ouvrir.
    regler(&mut base, "n_importe");
    assert!(edition::refus_sur(&mut base, "creer_piece").unwrap().contains("ne se lit pas"));
}

fn saisie(edition: Option<&str>) -> assistant::Saisie {
    let annee = &gescom_noyau::utils::maintenant_iso()[..4];
    assistant::Saisie {
        patron_nom: "Moussa".into(),
        patron_pseudo: "moussa".into(),
        mot_de_passe: "Boutique-2026".into(),
        societe: "Boutique Moussa".into(),
        date_debut: format!("{annee}-01-01"),
        date_fin: format!("{annee}-12-31"),
        tva_pct: 18,
        magasin: "Magasin".into(),
        edition: edition.map(str::to_string),
        ..Default::default()
    }
}

#[test]
fn l_assistant_choisit_l_edition_et_ne_repond_pas_pour_la_tva() {
    for (demande, attendue, tva) in [(None, Edition::Complet, 1), (Some("simplifie"), Edition::Simplifie, 0)] {
        let mut base = base_neuve();
        let patron: String = base
            .lire_une("SELECT utilisateur_id FROM utilisateur_auth WHERE pseudo = 'admin'", &[], |r| r.get::<String>(0))
            .unwrap()
            .unwrap();
        assistant::terminer_sur(&mut base, &patron, saisie(demande)).expect("assistant");
        assert_eq!(edition::lire_sur(&mut base), Ok(attendue));
        let ecrites = compter(&mut base, "SELECT CAST(COUNT(*) AS BIGINT) FROM config_app WHERE cle LIKE 'tva_par_defaut:%'", &[]);
        assert_eq!(ecrites, tva, "{demande:?}");
    }
    let mut base = base_neuve();
    let patron: String = base
        .lire_une("SELECT utilisateur_id FROM utilisateur_auth WHERE pseudo = 'admin'", &[], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    assert!(assistant::terminer_sur(&mut base, &patron, saisie(Some("gratuit"))).unwrap_err().contains("inconnue"));
    assert!(assistant::a_faire_sur(&mut base), "rien n'est écrit");
}

#[test]
fn tout_passe_le_detecteur() {
    let mut base = boutique();
    let prix = article_unite(&mut base, "Sucre").3;
    base.auditer(true);
    let v = vendre(&mut base, 2.0, 2 * prix);
    rendre(&mut base, &v, 1.0, "remboursement", vec![], None).unwrap();
    menu::lire_menu_sur(&mut base).unwrap();
    edition::refus_sur(&mut base, "creer_piece").unwrap();
}
