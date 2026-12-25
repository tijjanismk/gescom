//! Lot 2 de la revue du 20/11/2026 (A3, A4, A8, B1, B3, B9, C4, D8, I3) :
//! un statut ne change que par les chemins permis. Chaque scenario joue
//! le geste INTERDIT, puis verifie que stock, caisse et creance n'ont pas
//! bouge, sur les deux moteurs et dans les deux versions (`Base` et la
//! fenetre).
//!
//!   cargo test -p gescom-noyau --test etats_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test etats_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::achats::{self, LigneAchat, LigneRetourFournisseur};
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::parametres;
use gescom_noyau::{caisse, chantiers, cheques, creances, pieces, pieces_pos};
use serde_json::Value;

/// Les deux versions jouent les memes scenarios ; celle de la fenetre
/// n'existe que sur SQLite.
#[derive(Clone, Copy, Debug, PartialEq)]
enum V {
    Serveur,
    Fenetre,
}
use V::*;

fn versions() -> Vec<V> {
    if std::env::var("GESCOM_PG").is_ok() {
        vec![Serveur]
    } else {
        vec![Serveur, Fenetre]
    }
}

macro_rules! conn {
    ($b:expr) => {
        $b.sqlite_mut().unwrap()
    };
}

fn id(v: &Value) -> String {
    v["id"].as_str().or(v["piece_id"].as_str()).unwrap().to_string()
}

fn vendre(base: &mut Base, quantite: f64, comptant: bool) -> (String, i64) {
    let depot = depot_defaut(base);
    let sucre = article_unite(base, "Sucre");
    let client = client_reel(base);
    let montant = (sucre.3 as f64 * quantite).round() as i64;
    let l = ParamsLigneInput {
        article_id: sucre.0.clone(),
        unite_vente_id: sucre.1.clone(),
        depot_source_id: depot.clone(),
        source_approvisionnement: "stock".into(),
        quantite,
        facteur: sucre.2,
        prix_reference: sucre.3,
        prix_pratique: sucre.3,
        taux_tva: None,
        a_decouvert: None,
    };
    let mode = if comptant { "comptant" } else { "credit" };
    let v = argent::creer_vente_sur_base(base, client, depot, mode.into(), vec![l], None, comptant.then_some(montant), None, None)
        .expect("vente");
    (v["vente_id"].as_str().unwrap().to_string(), montant)
}

fn statut_vente(base: &mut Base, vente: &str) -> String {
    base.lire_une("SELECT statut FROM vente WHERE id = ?1", &parametres![vente], |r| r.get::<String>(0)).unwrap().unwrap()
}

fn poser_statut_vente(base: &mut Base, vente: &str, statut: &str) {
    base.executer("UPDATE vente SET statut = ?1 WHERE id = ?2", &parametres![statut, vente]).unwrap();
}

fn paye(base: &mut Base, vente: &str) -> i64 {
    compter(base, "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM paiement WHERE vente_id = ?1", &parametres![vente])
}

/// Entrees moins sorties, tous moyens : ce que le livre de caisse dit.
fn livre_de_caisse(base: &mut Base) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT) FROM mouvement_caisse",
        &[],
    )
}

fn sucre_en_stock(base: &mut Base) -> f64 {
    let sucre = article_unite(base, "Sucre");
    let depot = depot_defaut(base);
    stock(base, &sucre.0, &depot)
}

// ---------------------------------------------------------------------
//  Le cheque (A3)
// ---------------------------------------------------------------------

fn changer_cheque(base: &mut Base, v: V, cheque: &str, statut: &str) -> Result<Value, String> {
    match v {
        Serveur => cheques::changer_statut_cheque_sur_base(base, cheque.into(), statut.into(), None),
        Fenetre => cheques::changer_statut_cheque(conn!(base), cheque.into(), statut.into(), None),
    }
}

/// Une vente payee par cheque : (vente, montant, paiement, cheque).
fn vente_par_cheque(base: &mut Base) -> (String, i64, String, String) {
    ouvrir_caisse(base);
    let (vente, montant) = vendre(base, 2.0, false);
    creances::regler_creance_sur_base(base, vente.clone(), montant, "cheque".into(), None).unwrap();
    let paiement: String = base
        .lire_une("SELECT id FROM paiement WHERE vente_id = ?1", &parametres![vente.clone()], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    let cheque = cheques::enregistrer_cheque_sur_base(
        base, Some(paiement.clone()), Some(vente.clone()), "77".into(), "BDM".into(), None, montant, None, None,
    )
    .unwrap();
    (vente, montant, paiement, cheque)
}

#[test]
fn un_cheque_rejete_ne_se_rejette_pas_deux_fois() {
    for v in versions() {
        let mut base = base_avec_demo();
        let (vente, _, _, cheque) = vente_par_cheque(&mut base);
        changer_cheque(&mut base, v, &cheque, "depose").unwrap();
        changer_cheque(&mut base, v, &cheque, "rejete").unwrap();
        assert_eq!((paye(&mut base, &vente), livre_de_caisse(&mut base)), (0, 0), "{v:?}");
        for statut in ["rejete", "recu", "depose", "encaisse"] {
            let e = changer_cheque(&mut base, v, &cheque, statut).unwrap_err();
            assert!(e.contains("rejeté"), "{v:?} {statut} : {e}");
        }
        // Avant : −100 000 deux fois, la vente devait plus que son prix.
        assert_eq!((paye(&mut base, &vente), livre_de_caisse(&mut base)), (0, 0), "{v:?}");
        assert_eq!(statut_vente(&mut base, &vente), "creance_ouverte", "{v:?}");
    }
}

#[test]
fn le_cycle_du_cheque_avance_et_un_depot_se_defait() {
    for v in versions() {
        let mut base = base_avec_demo();
        let (_, _, _, cheque) = vente_par_cheque(&mut base);
        changer_cheque(&mut base, v, &cheque, "depose").unwrap();
        changer_cheque(&mut base, v, &cheque, "recu").unwrap();
        changer_cheque(&mut base, v, &cheque, "encaisse").unwrap();
        assert!(changer_cheque(&mut base, v, &cheque, "rejete").unwrap_err().contains("encaissé"), "{v:?}");
    }
}

/// Le reglement a deja ete annule a la main ; la banque rejette ensuite
/// le cheque : le client ne doit pas etre compte deux fois.
#[test]
fn rejeter_un_cheque_dont_le_reglement_est_annule_ne_compte_rien_de_plus() {
    for v in versions() {
        let mut base = base_avec_demo();
        let (vente, _, paiement, cheque) = vente_par_cheque(&mut base);
        creances::annuler_reglement_sur_base(&mut base, paiement, "erreur".into(), false, None).unwrap();
        let avant = (paye(&mut base, &vente), livre_de_caisse(&mut base));
        assert_eq!(avant.0, 0);
        changer_cheque(&mut base, v, &cheque, "rejete").unwrap();
        assert_eq!((paye(&mut base, &vente), livre_de_caisse(&mut base)), avant, "{v:?}");
    }
}

#[test]
fn un_cheque_rejete_ne_ressuscite_pas_une_vente_close() {
    for v in versions() {
        for clos in ["annulee", "irrecouvrable"] {
            let mut base = base_avec_demo();
            let (vente, _, _, cheque) = vente_par_cheque(&mut base);
            poser_statut_vente(&mut base, &vente, clos);
            changer_cheque(&mut base, v, &cheque, "rejete").unwrap();
            assert_eq!(statut_vente(&mut base, &vente), clos, "{v:?}");
        }
    }
}

// ---------------------------------------------------------------------
//  Le reglement et la vente (A4, D8)
// ---------------------------------------------------------------------

#[test]
fn on_n_annule_pas_un_reglement_d_une_vente_annulee() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let (vente, montant) = vendre(&mut base, 2.0, true);
        let paiement: String = base
            .lire_une("SELECT id FROM paiement WHERE vente_id = ?1", &parametres![vente.clone()], |r| r.get::<String>(0))
            .unwrap()
            .unwrap();
        poser_statut_vente(&mut base, &vente, "annulee");
        let e = match v {
            Serveur => creances::annuler_reglement_sur_base(&mut base, paiement, "erreur".into(), true, None),
            Fenetre => creances::annuler_reglement(conn!(base), paiement, "erreur".into(), true, None),
        }
        .unwrap_err();
        assert!(e.contains("annulée"), "{v:?} : {e}");
        assert_eq!((paye(&mut base, &vente), livre_de_caisse(&mut base)), (montant, montant), "{v:?} : rien ne sort");
        assert_eq!(statut_vente(&mut base, &vente), "annulee", "{v:?}");
    }
}

#[test]
fn seule_une_creance_se_marque_irrecouvrable() {
    let marquer = |base: &mut Base, v: V, vente: &str| match v {
        Serveur => chantiers::marquer_irrecouvrable_sur_base(base, vente.into(), "parti".into()),
        Fenetre => chantiers::marquer_irrecouvrable(conn!(base), vente.into(), "parti".into()),
    };
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let (annulee, _) = vendre(&mut base, 1.0, false);
        poser_statut_vente(&mut base, &annulee, "annulee");
        // Avant : elle revenait dans le chiffre d'affaires et la TVA.
        assert!(marquer(&mut base, v, &annulee).unwrap_err().contains("annulée"), "{v:?}");
        assert_eq!(statut_vente(&mut base, &annulee), "annulee", "{v:?}");
        assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM creance_irrecouvrable", &[]), 0, "{v:?}");
        let (due, _) = vendre(&mut base, 1.0, false);
        marquer(&mut base, v, &due).unwrap();
        assert_eq!(statut_vente(&mut base, &due), "irrecouvrable", "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  La session de caisse (A8)
// ---------------------------------------------------------------------

#[test]
fn une_caisse_fermee_ne_se_referme_pas() {
    let fermer = |base: &mut Base, v: V, s: &str, compte: i64| match v {
        Serveur => caisse::fermer_session_caisse_sur(base, s.into(), compte),
        Fenetre => caisse::fermer_session_caisse(conn!(base), s.into(), compte),
    };
    for v in versions() {
        let mut base = base_avec_demo();
        let s = caisse::ouvrir_session_caisse_sur(&mut base, 20_000, "patron".into()).unwrap();
        fermer(&mut base, v, &s, 5_000).unwrap();
        // Avant : l'ecart de −15 000 se reecrivait a 0, sans trace.
        assert!(fermer(&mut base, v, &s, 20_000).unwrap_err().contains("déjà fermée"), "{v:?}");
        assert_eq!(compter(&mut base, "SELECT ecart FROM session_caisse WHERE id = ?1", &parametres![s]), -15_000, "{v:?}");
    }
}

#[test]
fn un_fond_de_caisse_negatif_est_refuse() {
    for v in versions() {
        let mut base = base_avec_demo();
        let e = match v {
            Serveur => caisse::ouvrir_session_caisse_sur(&mut base, -500, "patron".into()),
            Fenetre => caisse::ouvrir_session_caisse(conn!(base), -500, "patron".into()),
        }
        .unwrap_err();
        assert!(e.contains("négatif"), "{v:?} : {e}");
        assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM session_caisse", &[]), 0, "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  Les pieces (B1, B3, B9, C4, I3)
// ---------------------------------------------------------------------

fn annuler(base: &mut Base, v: V, piece: &str) -> Result<(), String> {
    match v {
        Serveur => pieces::annuler_piece_sur_base(base, piece.into(), None),
        Fenetre => pieces::annuler_piece(conn!(base), piece.into(), None),
    }
}

fn changer_piece(base: &mut Base, v: V, piece: &str, statut: &str) -> Result<(), String> {
    match v {
        Serveur => pieces::changer_statut_piece_sur_base(base, piece.into(), statut.into()),
        Fenetre => pieces::changer_statut_piece(conn!(base), piece.into(), statut.into()),
    }
}

fn convertir(base: &mut Base, piece: &str, vers: &str) -> String {
    id(&pieces::convertir_piece_sur_base(base, piece.into(), vers.into()).expect(vers))
}

fn piece_client(base: &mut Base, genre: &str, quantite: f64) -> String {
    let sucre = article_unite(base, "Sucre");
    let client = client_reel(base);
    id(&pieces::creer_piece_sur_base(base, client, genre.into(), vec![ligne(&sucre, quantite)], None, None, None, None, None, None)
        .expect(genre))
}

fn achat_a_credit(base: &mut Base, f: &str, quantite: f64) -> String {
    let sucre = article_unite(base, "Sucre");
    let l = LigneAchat { article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: sucre.2, prix_achat: 500 };
    id(&achats::enregistrer_achat_sur_base(base, Some(f.into()), None, vec![l], Some("credit".into()), None, None, None, None, None)
        .expect("achat"))
}

#[test]
fn annuler_une_facture_fournisseur_entree_en_stock_est_refuse() {
    for v in versions() {
        let mut base = base_avec_demo();
        let f = fournisseur(&mut base, "Grossiste");
        let faf = achat_a_credit(&mut base, &f, 100.0);
        let avant = sucre_en_stock(&mut base);
        // Avant : la dette partait, les 100 sacs restaient.
        let e = annuler(&mut base, v, &faf).unwrap_err();
        assert!(e.contains("avoir fournisseur"), "{v:?} : {e}");
        assert_eq!(statut_piece(&mut base, &faf), "emis", "{v:?}");
        assert_eq!(sucre_en_stock(&mut base), avant, "{v:?}");
        // Le chemin que le refus indique : dette et marchandise ensemble.
        achats::annuler_facture_fournisseur_par_avoir_sur_base(&mut base, faf.clone(), None, None, None, None).unwrap();
        assert_eq!((statut_piece(&mut base, &faf).as_str(), sucre_en_stock(&mut base)), ("annule", avant - 100.0), "{v:?}");
    }
}

#[test]
fn annuler_un_avoir_fournisseur_dont_la_marchandise_est_partie_est_refuse() {
    for v in versions() {
        let mut base = base_avec_demo();
        let f = fournisseur(&mut base, "Grossiste");
        let faf = achat_a_credit(&mut base, &f, 10.0);
        let sucre = article_unite(&mut base, "Sucre");
        let l = LigneRetourFournisseur { article_id: sucre.0, unite_vente_id: sucre.1, quantite: 4.0, facteur: sucre.2, prix_achat: 500 };
        let avf = id(&achats::enregistrer_retour_fournisseur_sur_base(&mut base, f, None, vec![l], Some(faf), None, None, None, None).unwrap());
        let avant = sucre_en_stock(&mut base);
        assert!(annuler(&mut base, v, &avf).unwrap_err().contains("repartie"), "{v:?}");
        assert_eq!((statut_piece(&mut base, &avf).as_str(), sucre_en_stock(&mut base)), ("emis", avant), "{v:?}");
    }
}

#[test]
fn annuler_la_facture_rend_son_bon_facturable_ou_annulable() {
    for v in versions() {
        let mut base = base_avec_demo();
        let depart = sucre_en_stock(&mut base);
        let commande = piece_client(&mut base, "commande_client", 6.0);
        let bon = convertir(&mut base, &commande, "bon_livraison");
        let facture = convertir(&mut base, &bon, "facture");
        assert_eq!(statut_piece(&mut base, &bon), "transfere");
        annuler(&mut base, v, &facture).unwrap();
        // Avant : le bon restait « transfere », ni facturable ni annulable.
        assert_eq!(statut_piece(&mut base, &bon), "emis", "{v:?}");
        assert_eq!(sucre_en_stock(&mut base), depart - 6.0, "{v:?} : la marchandise est toujours chez le client");

        let refaite = convertir(&mut base, &bon, "facture");
        annuler(&mut base, v, &refaite).unwrap();
        annuler(&mut base, v, &bon).unwrap();
        assert_eq!(sucre_en_stock(&mut base), depart, "{v:?} : le bon annule, la marchandise revient");
        assert_eq!(statut_piece(&mut base, &commande), "emis", "{v:?} : et la commande peut etre livree a nouveau");
    }
}

#[test]
fn la_facture_fournisseur_d_un_bon_s_annule_et_le_bon_redevient_facturable() {
    for v in versions() {
        let mut base = base_avec_demo();
        let f = fournisseur(&mut base, "Grossiste");
        let sucre = article_unite(&mut base, "Sucre");
        let bcf = id(&pieces::creer_piece_fournisseur_sur_base(
            &mut base, f, "bon_commande_fournisseur".into(), vec![ligne(&sucre, 8.0)], None, None, None, None, None,
        )
        .unwrap());
        let brf = convertir(&mut base, &bcf, "bon_reception");
        changer_piece(&mut base, v, &brf, "emis").unwrap();
        let faf = convertir(&mut base, &brf, "facture_fournisseur");
        achats::valider_facture_fournisseur_sur_base(&mut base, faf.clone(), "credit".into(), None, None, None).unwrap();
        let avant = sucre_en_stock(&mut base);
        // Le stock est entre par le bon, pas par la facture : l'annuler ne
        // laisse rien d'orphelin.
        annuler(&mut base, v, &faf).unwrap();
        assert_eq!((statut_piece(&mut base, &brf).as_str(), sucre_en_stock(&mut base)), ("emis", avant), "{v:?}");
        convertir(&mut base, &brf, "facture_fournisseur");
    }
}

#[test]
fn un_statut_pose_a_la_main_ne_court_circuite_pas_son_geste() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let commande = piece_client(&mut base, "commande_client", 6.0);
        let bon = convertir(&mut base, &commande, "bon_livraison");
        let avant = sucre_en_stock(&mut base);
        for statut in ["annule", "paye", "validee", "transfere", "n_importe"] {
            assert!(changer_piece(&mut base, v, &bon, statut).is_err(), "{v:?} {statut}");
        }
        assert_eq!((statut_piece(&mut base, &bon).as_str(), sucre_en_stock(&mut base)), ("emis", avant), "{v:?}");

        let facture = piece_client(&mut base, "facture", 1.0);
        assert!(changer_piece(&mut base, v, &facture, "paye").is_err(), "{v:?} : payee sans un franc");
        changer_piece(&mut base, v, &facture, "emis").unwrap();
        assert!(changer_piece(&mut base, v, &facture, "brouillon").is_err(), "{v:?} : une facture emise est figee");
        // Un document de travail va et vient.
        let devis = piece_client(&mut base, "devis", 1.0);
        for statut in ["emis", "accepte", "brouillon"] {
            changer_piece(&mut base, v, &devis, statut).unwrap();
        }
    }
}

#[test]
fn seule_la_facture_d_une_vente_se_fige() {
    let figer = |base: &mut Base, v: V, p: &str| match v {
        Serveur => pieces_pos::valider_facture_credit_sur_base(base, p.into()),
        Fenetre => pieces_pos::valider_facture_credit(conn!(base), p.into()),
    };
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        // Une facture payee repassait « validee », donc dans les impayes.
        let payee = piece_client(&mut base, "facture", 1.0);
        argent::valider_facture_sur_base(&mut base, payee.clone(), "comptant".into(), None, None, None).unwrap();
        assert!(figer(&mut base, v, &payee).is_err(), "{v:?}");
        assert_eq!(statut_piece(&mut base, &payee), "paye", "{v:?}");
        // Ni un devis, ni une facture qui n'a rien vendu.
        for genre in ["devis", "facture"] {
            let p = piece_client(&mut base, genre, 1.0);
            assert!(figer(&mut base, v, &p).is_err(), "{v:?} {genre}");
            assert_eq!(statut_piece(&mut base, &p), "brouillon", "{v:?} {genre}");
        }
        let (vente, _) = vendre(&mut base, 1.0, false);
        let client = client_reel(&mut base);
        let f = id(&argent::creer_facture_depuis_vente_sur_base(&mut base, vente, client, "credit".into(), None).unwrap());
        figer(&mut base, v, &f).unwrap();
        assert_eq!(statut_piece(&mut base, &f), "validee", "{v:?}");
    }
}

#[test]
fn on_ne_rend_rien_sur_une_facture_fournisseur_en_brouillon() {
    for v in versions() {
        let mut base = base_avec_demo();
        let f = fournisseur(&mut base, "Grossiste");
        let sucre = article_unite(&mut base, "Sucre");
        let brouillon = id(&pieces::creer_piece_fournisseur_sur_base(
            &mut base, f.clone(), "facture_fournisseur".into(), vec![ligne(&sucre, 10.0)], None, None, None, None, None,
        )
        .unwrap());
        let retournables = match v {
            Serveur => achats::lire_factures_fournisseur_retournables_sur_base(&mut base, f.clone()),
            Fenetre => achats::lire_factures_fournisseur_retournables(conn!(base), f.clone()),
        }
        .unwrap();
        assert!(retournables.is_empty(), "{v:?} : {retournables:?}");

        let avant = sucre_en_stock(&mut base);
        let l = LigneRetourFournisseur { article_id: sucre.0, unite_vente_id: sucre.1, quantite: 2.0, facteur: sucre.2, prix_achat: 500 };
        let e = match v {
            Serveur => achats::enregistrer_retour_fournisseur_sur_base(&mut base, f, None, vec![l], Some(brouillon), None, None, None, None),
            Fenetre => achats::enregistrer_retour_fournisseur(conn!(base), f, None, vec![l], Some(brouillon), None, None, None, None),
        }
        .unwrap_err();
        assert!(e.contains("brouillon"), "{v:?} : {e}");
        assert_eq!(sucre_en_stock(&mut base), avant, "{v:?}");
        assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM piece_commerciale WHERE type_piece = 'avoir_fournisseur'", &[]), 0, "{v:?}");
    }
}

#[test]
fn tout_passe_le_detecteur() {
    let mut base = base_avec_demo();
    let (_, _, _, cheque) = vente_par_cheque(&mut base);
    let commande = piece_client(&mut base, "commande_client", 2.0);
    let bon = convertir(&mut base, &commande, "bon_livraison");
    let facture = convertir(&mut base, &bon, "facture");
    let f = fournisseur(&mut base, "Grossiste");
    let faf = achat_a_credit(&mut base, &f, 3.0);
    let (vente, _) = vendre(&mut base, 1.0, false);
    let client = client_reel(&mut base);
    let pos = id(&argent::creer_facture_depuis_vente_sur_base(&mut base, vente, client, "credit".into(), None).unwrap());
    let session: String = base.lire_une("SELECT id FROM session_caisse", &[], |r| r.get::<String>(0)).unwrap().unwrap();
    base.auditer(true);
    changer_cheque(&mut base, Serveur, &cheque, "rejete").unwrap();
    annuler(&mut base, Serveur, &facture).unwrap();
    annuler(&mut base, Serveur, &faf).unwrap_err();
    annuler(&mut base, Serveur, &bon).unwrap();
    pieces_pos::valider_facture_credit_sur_base(&mut base, pos).unwrap();
    caisse::fermer_session_caisse_sur(&mut base, session, 0).unwrap();
}
