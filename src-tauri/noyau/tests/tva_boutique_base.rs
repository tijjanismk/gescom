//! D68 — « La boutique facture-t-elle la TVA ? Non » la coupe vraiment,
//! au comptoir comme sur les pieces client, meme pour un article qui
//! porte 18 %. Avant, seuls les NOUVEAUX articles suivaient : le comptoir
//! ajoutait toujours la TVA des anciens.
//!
//!   cargo test -p gescom-noyau --test tva_boutique_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test tva_boutique_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::coeur::plafonds::Plafonds;
use gescom_noyau::{assistant, auteur, auth, catalogue, pieces, plafonds, unites};

/// Tout le catalogue a 18 %, puis la reponse de la boutique.
fn boutique(reponse: Option<i64>) -> Base {
    let mut base = base_avec_demo();
    base.executer("UPDATE article SET taux_tva_defaut = 0.18", &[]).unwrap();
    if let Some(pct) = reponse {
        assistant::definir_tva_boutique_sur(&mut base, pct, false).unwrap();
    }
    base
}

/// Le taux que le comptoir et la fenetre des pieces recoivent.
fn taux_servi(base: &mut Base) -> f64 {
    let v = catalogue::lire_articles_avec_unites_sur(base, true, None).unwrap();
    let t: Vec<f64> = v.iter().map(|a| a["taux_tva_defaut"].as_f64().unwrap()).collect();
    assert!(!t.is_empty() && t.iter().all(|x| x == &t[0]), "{t:?}");
    t[0]
}

fn vendre(base: &mut Base, pratique: i64, taux: Option<f64>) -> Result<serde_json::Value, String> {
    let depot = depot_defaut(base);
    let client = client_reel(base);
    let sucre = article_unite(base, "Sucre");
    let l = ParamsLigneInput {
        article_id: sucre.0, unite_vente_id: sucre.1, depot_source_id: depot.clone(),
        source_approvisionnement: "stock".into(), quantite: 1.0, facteur: sucre.2,
        prix_reference: sucre.3, prix_pratique: pratique, taux_tva: taux, a_decouvert: None,
    };
    argent::creer_vente_sur_base(base, client, depot, "credit".into(), vec![l], None, None, None, None)
}

fn tva_des_ventes(base: &mut Base) -> i64 {
    compter(base, "SELECT CAST(COALESCE(SUM(montant_tva), 0) AS BIGINT) FROM ligne_vente", &[])
}

fn piece(base: &mut Base, genre: &str, taux: f64) -> Result<serde_json::Value, String> {
    let sucre = article_unite(base, "Sucre");
    let client = client_reel(base);
    let mut l = ligne(&sucre, 1.0);
    l.taux_tva = taux;
    pieces::creer_piece_sur_base(base, client, genre.into(), vec![l], None, None, None, None, None, None)
}

#[test]
fn non_coupe_la_tva_du_comptoir_meme_sur_un_article_taxe() {
    let mut base = boutique(Some(0));
    assert_eq!(taux_servi(&mut base), 0.0, "le comptoir n'ajoute rien");
    let p = article_unite(&mut base, "Sucre").3;
    vendre(&mut base, p, Some(0.0)).expect("au prix affiché");
    assert_eq!(tva_des_ventes(&mut base), 0);
    // La fiche de l'article, elle, n'est pas reecrite.
    assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM article WHERE taux_tva_defaut < 0.18", &[]), 0);
}

#[test]
fn un_panier_ouvert_avant_la_coupure_est_refuse_et_rien_ne_s_ecrit() {
    let mut base = boutique(Some(0));
    let p = article_unite(&mut base, "Sucre").3;
    let e = vendre(&mut base, (p as f64 * 1.18).round() as i64, Some(0.18)).unwrap_err();
    assert!(e.contains("TVA") && e.contains("panier"), "{e}");
    assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM vente", &[]), 0);
}

#[test]
fn oui_et_sans_reponse_suivent_le_taux_de_chaque_article() {
    for reponse in [Some(18), None] {
        let mut base = boutique(reponse);
        assert_eq!(taux_servi(&mut base), 0.18, "{reponse:?}");
        let p = article_unite(&mut base, "Sucre").3;
        vendre(&mut base, (p as f64 * 1.18).round() as i64, Some(0.18)).unwrap_or_else(|e| panic!("{reponse:?} : {e}"));
        assert!(tva_des_ventes(&mut base) > 0, "{reponse:?}");
        piece(&mut base, "facture", 0.18).unwrap_or_else(|e| panic!("{reponse:?} : {e}"));
    }
}

/// Le prix affiche baisse de la TVA : ce n'est pas une remise de 15 %.
#[test]
fn la_coupure_n_est_pas_prise_pour_une_remise() {
    let mut base = boutique(Some(0));
    let fanta = auth::creer_utilisateur_sur_base(
        &mut base, "Fanta".into(), "fanta".into(), None, "fanta-secret".into(), "caissier".into(), "test".into(),
    ).unwrap();
    plafonds::definir_role_sur(
        &mut base, "caissier", Plafonds { remise_max_pct: Some(0.0), remboursement_max: None, credit_max: None },
    ).unwrap();
    let _g = auteur::poser(&fanta);
    let sucre = article_unite(&mut base, "Sucre");
    assert_eq!(unites::lire_sur(&mut base, &sucre.0, &sucre.1).unwrap().reference_ttc, sucre.3);
    vendre(&mut base, sucre.3, Some(0.0)).expect("vendu au prix de référence");
}

#[test]
fn non_vaut_pour_une_piece_client_pas_pour_l_avoir_d_une_ancienne_vente() {
    let mut base = boutique(Some(0));
    for genre in ["devis", "facture"] {
        let e = piece(&mut base, genre, 0.18).unwrap_err();
        assert!(e.contains("TVA"), "{genre} : {e}");
        piece(&mut base, genre, 0.0).expect(genre);
    }
    piece(&mut base, "avoir_client", 0.18).expect("rend la TVA d'une vente d'avant");
    // Une facture saisie avant la coupure se valide avec sa TVA.
    let mut avant = boutique(Some(18));
    let f = piece(&mut avant, "facture", 0.18).unwrap()["id"].as_str().unwrap().to_string();
    assistant::definir_tva_boutique_sur(&mut avant, 0, false).unwrap();
    argent::valider_facture_sur_base(&mut avant, f, "credit".into(), None, None, None).expect("valider");
    assert!(tva_des_ventes(&mut avant) > 0, "un document déjà fait ne change pas");
}

#[test]
fn chaque_societe_a_sa_reponse() {
    let mut base = boutique(Some(0));
    base.choisir_dossier("dossier-b").unwrap();
    assert_eq!(assistant::tva_boutique_sur(&mut base), None);
    let origine = gescom_noyau::dossiers::DOSSIER_DEFAUT;
    base.choisir_dossier(origine).unwrap();
    assert_eq!(assistant::tva_boutique_sur(&mut base), Some(0));
}

/// Parametres -> Societe garde le fond de caisse : il ne doit pas
/// repondre « Non » a la place de la boutique.
#[test]
fn changer_le_fond_de_caisse_ne_repond_pas_a_la_question() {
    let mut base = boutique(None);
    assistant::definir_reglages_dossier_sur(&mut base, 0, 10_000, None).unwrap();
    assert_eq!(assistant::tva_boutique_sur(&mut base), None);
    assert_eq!(taux_servi(&mut base), 0.18);
    // Repondue, elle suit.
    assistant::definir_tva_boutique_sur(&mut base, 18, false).unwrap();
    assistant::definir_reglages_dossier_sur(&mut base, 18, 20_000, None).unwrap();
    assert_eq!(assistant::tva_boutique_sur(&mut base), Some(18));
}

#[test]
fn l_ecran_sait_combien_d_articles_portent_un_autre_taux() {
    let mut base = boutique(Some(0));
    let r = assistant::lire_reglages_dossier_sur(&mut base).unwrap();
    assert_eq!((r["nb_autre_taux"].clone(), r["tva_repondue"].clone()), (r["nb_articles"].clone(), true.into()));
    let r = assistant::definir_tva_boutique_sur(&mut base, 0, true).unwrap();
    assert_eq!(r["nb_autre_taux"], 0);
}

#[test]
fn la_fenetre_suit_la_meme_regle() {
    if std::env::var("GESCOM_PG").is_ok() {
        return;
    }
    let mut base = boutique(Some(0));
    let sucre = article_unite(&mut base, "Sucre");
    let conn = base.sqlite_mut().unwrap();
    let v = catalogue::lire_articles_avec_unites(conn, true, None).unwrap();
    assert!(v.iter().all(|a| a["taux_tva_defaut"] == 0.0));
    assert_eq!(unites::lire(conn, &sucre.0, &sucre.1).unwrap().reference_ttc, sucre.3);
}

#[test]
fn tout_passe_le_detecteur() {
    let mut base = boutique(Some(0));
    base.auditer(true);
    taux_servi(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    vendre(&mut base, p, None).expect("vente");
    piece(&mut base, "devis", 0.0).expect("devis");
    assistant::definir_reglages_dossier_sur(&mut base, 0, 5_000, None).expect("réglages");
}
