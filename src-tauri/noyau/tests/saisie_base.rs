//! Lot 3 de la revue du 20/11/2026 (A2, A10, B7, B10, C1, C2, D12, I1) :
//! le serveur juge la saisie, dans TOUTES les ecritures (D27). Chaque
//! scenario envoie ce que l'ecran n'enverrait jamais, puis verifie que
//! rien n'a bouge, sur les deux moteurs et dans les deux versions.
//!
//!   cargo test -p gescom-noyau --test saisie_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test saisie_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::achats::{self, LigneAchat, LigneRetourFournisseur};
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::coeur::plafonds::Plafonds;
use gescom_noyau::{auteur, auth, caisse, catalogue_csv, chantiers, fournisseurs, pieces, plafonds, retours};
use serde_json::Value;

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

/// Ce qu'un refus ne doit pas avoir change : ventes, paiements, livre de
/// caisse, mouvements de stock, pieces.
fn empreinte(base: &mut Base) -> Vec<i64> {
    ["vente", "paiement", "paiement_fournisseur", "mouvement_caisse", "mouvement_stock", "piece_commerciale", "retour"]
        .iter()
        .map(|t| compter(base, &format!("SELECT COUNT(*) FROM {t}"), &[]))
        .collect()
}

/// (article, unite, facteur, prix HT) du sac de 50 kg, TVA 18 %, 200 kg en
/// stock.
fn sac_de_riz(base: &mut Base) -> (String, String, f64, i64) {
    catalogue_csv::importer_articles_csv_sur_base(
        base,
        "Nom;Unite;Facteur;Prix;TVA %;Stock\nRiz brise;kg;1;650;18;200\nRiz brise;Sac;50;30000;18;".into(),
        Some(true),
        true,
        false,
    )
    .unwrap();
    base.lire_une(
        "SELECT a.id, u.id, u.facteur, u.prix_reference FROM article a JOIN unite_vente u ON u.article_id = a.id
         WHERE a.nom = 'Riz brise' AND u.libelle = 'Sac'",
        &[],
        |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<f64>(2)?, r.get::<i64>(3)?)),
    )
    .unwrap()
    .unwrap()
}

/// Une vente comme le poste l'envoie, chaque champ libre de mentir.
struct Vente {
    mode: &'static str,
    facteur: f64,
    reference: i64,
    pratique: i64,
    taux: f64,
    paye: Option<i64>,
    avoir: Option<i64>,
}

fn vendre(base: &mut Base, v: V, a: &(String, String, f64, i64), x: Vente) -> Result<Value, String> {
    let depot = depot_defaut(base);
    let client = client_reel(base);
    let l = vec![ParamsLigneInput {
        article_id: a.0.clone(),
        unite_vente_id: a.1.clone(),
        depot_source_id: depot.clone(),
        source_approvisionnement: "stock".into(),
        quantite: 1.0,
        facteur: x.facteur,
        prix_reference: x.reference,
        prix_pratique: x.pratique,
        taux_tva: Some(x.taux),
        a_decouvert: None,
    }];
    match v {
        Serveur => argent::creer_vente_sur_base(base, client, depot, x.mode.into(), l, None, x.paye, None, x.avoir),
        Fenetre => argent::creer_vente_sur(conn!(base), client, depot, x.mode.into(), l, None, x.paye, None, x.avoir),
    }
}

fn caissier(base: &mut Base) -> String {
    let c = auth::creer_utilisateur_sur_base(
        base, "Fanta".into(), "fanta".into(), None, "fanta-secret".into(), "caissier".into(), "test".into(),
    )
    .unwrap();
    let p = Plafonds { remise_max_pct: Some(15.0), remboursement_max: Some(50_000), credit_max: Some(20_000) };
    plafonds::definir_role_sur(base, "caissier", p).unwrap();
    c
}

// ---------------------------------------------------------------------
//  La vente : ce que le poste envoie ne se croit pas (C1, C2)
// ---------------------------------------------------------------------

#[test]
fn le_facteur_et_le_prix_de_reference_se_relisent_en_base() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sac = sac_de_riz(&mut base);
        let depot = depot_defaut(&mut base);
        // 30 000 HT, 35 400 TTC. Le poste pretend que le sac vaut 25 000 et
        // pese un kilo.
        let x = Vente { mode: "comptant", facteur: 1.0, reference: 25_000, pratique: 25_000, taux: 0.18, paye: Some(25_000), avoir: None };
        vendre(&mut base, v, &sac, x).unwrap();
        assert_eq!(stock(&mut base, &sac.0, &depot), 150.0, "{v:?} : un sac sort cinquante kilos");
        let reference = compter(&mut base, "SELECT prix_reference FROM ligne_vente", &[]);
        assert_eq!(reference, 35_400, "{v:?} : TTC, comme le comptoir le vend");
        let remises = compter(&mut base, "SELECT COUNT(*) FROM journal WHERE type_evenement = 'remise_accordee'", &[]);
        assert_eq!(remises, 1, "{v:?} : la remise laisse sa trace");
    }
}

#[test]
fn le_plafond_de_remise_se_juge_sur_le_vrai_prix() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sac = sac_de_riz(&mut base);
        let fanta = caissier(&mut base);
        let avant = empreinte(&mut base);
        let _auteur = auteur::poser(&fanta);
        let x = |reference, pratique| Vente { mode: "comptant", facteur: 50.0, reference, pratique, taux: 0.18, paye: Some(pratique), avoir: None };
        // 21 000 au lieu de 35 400, en annoncant 21 000 comme reference.
        let e = vendre(&mut base, v, &sac, x(21_000, 21_000)).unwrap_err();
        assert!(e.contains("votre plafond est 15 %"), "{v:?} : {e}");
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
        // Plein tarif, meme avec une vieille reference a l'ecran.
        vendre(&mut base, v, &sac, x(99_000, 35_400)).unwrap();
    }
}

#[test]
fn le_plafond_de_credit_se_juge_sur_ce_qui_reste_vraiment_du() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sac = sac_de_riz(&mut base);
        let fanta = caissier(&mut base);
        let client = client_reel(&mut base);
        let facture = id(&pieces::creer_piece_sur_base(&mut base, client, "facture".into(), vec![ligne(&sac, 1.0)], None, None, None, None, None, None).unwrap());
        let avant = empreinte(&mut base);
        let _auteur = auteur::poser(&fanta);
        let x = |mode, paye, avoir| Vente { mode, facteur: 50.0, reference: 35_400, pratique: 35_400, taux: 0.18, paye, avoir };
        for (quoi, essai) in [
            ("a credit", x("credit", None, None)),
            ("dite comptant, jamais payee", x("comptant", None, None)),
            ("payee d'un avoir qui n'existe pas", x("credit", None, Some(35_400))),
        ] {
            let e = vendre(&mut base, v, &sac, essai).unwrap_err();
            assert!(e.starts_with("Crédit de"), "{v:?} {quoi} : {e}");
        }
        let valider = |base: &mut Base, acompte| match v {
            Serveur => argent::valider_facture_sur_base(base, facture.clone(), "credit".into(), None, acompte, None),
            Fenetre => argent::valider_facture_sur(conn!(base), facture.clone(), "credit".into(), None, acompte, None),
        };
        assert!(valider(&mut base, None).unwrap_err().starts_with("Crédit de"), "{v:?} : la facture aussi");
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
        // Dix mille a credit : permis.
        vendre(&mut base, v, &sac, x("credit", Some(25_400), None)).unwrap();
        valider(&mut base, Some(20_000)).unwrap();
    }
}

#[test]
fn une_vente_au_mode_ou_a_l_unite_inconnus_est_refusee() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sac = sac_de_riz(&mut base);
        let avant = empreinte(&mut base);
        let x = |mode| Vente { mode, facteur: 50.0, reference: 35_400, pratique: 35_400, taux: 0.18, paye: Some(35_400), avoir: None };
        assert!(vendre(&mut base, v, &sac, x("Comptant")).unwrap_err().contains("inconnu"), "{v:?}");
        // L'unite d'un autre article.
        let sucre = article_unite(&mut base, "Sucre");
        let melange = (sac.0.clone(), sucre.1, 1.0, 1);
        assert!(vendre(&mut base, v, &melange, x("comptant")).unwrap_err().contains("unité"), "{v:?}");
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  Valider une facture (A2, B7)
// ---------------------------------------------------------------------

#[test]
fn valider_une_facture_juge_le_mode_et_l_acompte() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let client = client_reel(&mut base);
        let facture = id(&pieces::creer_piece_sur_base(&mut base, client, "facture".into(), vec![ligne(&sucre, 10.0)], None, None, None, None, None, None).unwrap());
        let total = 10 * sucre.3;
        let avant = empreinte(&mut base);
        for (mode, moyen, acompte) in [
            ("comptant", Some("avoir"), None),
            ("comptant", Some("Especes"), None),
            ("Comptant", None, None),
            ("credit", Some("avoir"), Some(100)),
            ("credit", None, Some(total + 1)),
            ("credit", None, Some(-500)),
        ] {
            let moyen = moyen.map(str::to_string);
            let r = match v {
                Serveur => argent::valider_facture_sur_base(&mut base, facture.clone(), mode.into(), moyen, acompte, None),
                Fenetre => argent::valider_facture_sur(conn!(base), facture.clone(), mode.into(), moyen, acompte, None),
            };
            assert!(r.is_err(), "{v:?} {mode} {acompte:?}");
            assert_eq!(empreinte(&mut base), avant, "{v:?} {mode} {acompte:?}");
            assert_eq!(statut_piece(&mut base, &facture), "brouillon", "{v:?}");
        }
    }
}

#[test]
fn une_facture_fournisseur_payee_comptant_ne_doit_plus_rien() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let sucre = article_unite(&mut base, "Sucre");
        let mut l = ligne(&sucre, 10.0);
        l.prix_unitaire = 10_000;
        l.taux_tva = 0.18;
        let facture = id(&pieces::creer_piece_fournisseur_sur_base(&mut base, f.clone(), "facture_fournisseur".into(), vec![l], None, None, None, None, None).unwrap());
        let valider = |base: &mut Base, mode: &str, acompte| match v {
            Serveur => achats::valider_facture_fournisseur_sur_base(base, facture.clone(), mode.into(), None, acompte, None),
            Fenetre => achats::valider_facture_fournisseur(conn!(base), facture.clone(), mode.into(), None, acompte, None),
        };
        let avant = empreinte(&mut base);
        assert!(valider(&mut base, "credit", Some(118_001)).is_err(), "{v:?} : plus que le total");
        assert!(valider(&mut base, "tout", None).is_err(), "{v:?}");
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
        // 100 000 HT, 118 000 TTC. Avant : 100 000 payes, 18 000 encore dus.
        valider(&mut base, "comptant", None).unwrap();
        let regle = compter(&mut base, "SELECT CAST(SUM(montant) AS BIGINT) FROM paiement_fournisseur", &[]);
        assert_eq!(regle, 118_000, "{v:?}");
        let etat = fournisseurs::lire_etat_dette_fournisseur_sur_base(&mut base, f).unwrap();
        assert_eq!(etat["total_du"].as_i64().unwrap_or(0), 0, "{v:?} {etat}");
    }
}

// ---------------------------------------------------------------------
//  L'argent qui sort (A10)
// ---------------------------------------------------------------------

#[test]
fn un_reglement_fournisseur_vise_sa_facture_et_un_moyen_connu() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let (a, b) = (fournisseur(&mut base, "Awa"), fournisseur(&mut base, "Bakary"));
        let achat = |base: &mut Base, f: &str| {
            let l = LigneAchat { article_id: sucre.0.clone(), unite_vente_id: sucre.1.clone(), quantite: 4.0, facteur: 1.0, prix_achat: 500 };
            id(&achats::enregistrer_achat_sur_base(base, Some(f.into()), None, vec![l], Some("credit".into()), None, None, None, None, None).unwrap())
        };
        let (_, de_b) = (achat(&mut base, &a), achat(&mut base, &b));
        let brouillon = id(&pieces::creer_piece_fournisseur_sur_base(&mut base, a.clone(), "facture_fournisseur".into(), vec![ligne(&sucre, 1.0)], None, None, None, None, None).unwrap());
        let regler = |base: &mut Base, mode: &str, piece: Option<String>| match v {
            Serveur => argent::regler_dette_fournisseur_sur_base(base, a.clone(), 1_000, mode.into(), None, piece),
            Fenetre => argent::regler_dette_fournisseur(conn!(base), a.clone(), 1_000, mode.into(), None, piece),
        };
        let avant = empreinte(&mut base);
        for (mode, piece) in [("Especes", None), ("avoir", None), ("especes", Some(de_b)), ("especes", Some(brouillon)), ("especes", Some("x".to_string()))] {
            assert!(regler(&mut base, mode, piece.clone()).is_err(), "{v:?} {mode} {piece:?}");
        }
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
        regler(&mut base, "especes", None).unwrap();
    }
}

#[test]
fn une_depense_et_un_retour_ont_un_mode_connu() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sac = sac_de_riz(&mut base);
        let x = Vente { mode: "comptant", facteur: 50.0, reference: 35_400, pratique: 35_400, taux: 0.18, paye: Some(35_400), avoir: None };
        let vente = vendre(&mut base, Serveur, &sac, x).unwrap()["vente_id"].as_str().unwrap().to_string();
        let ligne: String = base.lire_une("SELECT id FROM ligne_vente", &[], |r| r.get::<String>(0)).unwrap().unwrap();
        let avant = empreinte(&mut base);

        let e = match v {
            Serveur => caisse::enregistrer_depense_sur_base(&mut base, 500, "Taxi".into(), None, Some("Especes".into()), None),
            Fenetre => caisse::enregistrer_depense(conn!(base), 500, "Taxi".into(), None, Some("Especes".into()), None),
        };
        assert!(e.unwrap_err().contains("inconnu"), "{v:?} : elle echappait au rapprochement");

        for (mode, moyen) in [("cadeau", None), ("remboursement", Some("avoir")), ("remboursement", Some("Especes"))] {
            let moyen = moyen.map(str::to_string);
            let r = match v {
                Serveur => retours::enregistrer_retour_sur_base(&mut base, vente.clone(), ligne.clone(), 1.0, mode.into(), moyen, None, None, None, None, None),
                Fenetre => retours::enregistrer_retour_sur(conn!(base), vente.clone(), ligne.clone(), 1.0, mode.into(), moyen, None, None, None, None, None),
            };
            assert!(r.is_err(), "{v:?} {mode} : le stock remontait sans rien rendre au client");
        }
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  Le stock (B10) et la TVA (D12)
// ---------------------------------------------------------------------

#[test]
fn le_stock_ne_bouge_pas_sur_une_quantite_absurde() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let depot = depot_defaut(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let avant = empreinte(&mut base);
        for q in [-10.0, 0.0, f64::NAN] {
            let l = vec![LigneRetourFournisseur { article_id: sucre.0.clone(), unite_vente_id: sucre.1.clone(), quantite: q, facteur: 1.0, prix_achat: 500 }];
            let retour = match v {
                Serveur => achats::enregistrer_retour_fournisseur_sur_base(&mut base, f.clone(), None, l, None, None, None, None, None),
                Fenetre => achats::enregistrer_retour_fournisseur(conn!(base), f.clone(), None, l, None, None, None, None, None),
            };
            assert!(retour.is_err(), "{v:?} retour {q}");
            let entree = match v {
                Serveur => fournisseurs::enregistrer_entree_stock_sur_base(&mut base, sucre.0.clone(), None, q, None, None, None),
                Fenetre => fournisseurs::enregistrer_entree_stock(conn!(base), sucre.0.clone(), None, q, None, None, None),
            };
            assert!(entree.is_err(), "{v:?} entree {q}");
        }
        for q in [-1.0, f64::NAN] {
            let r = match v {
                Serveur => fournisseurs::enregistrer_ajustement_inventaire_sur_base(&mut base, sucre.0.clone(), depot.clone(), q, None, None),
                Fenetre => fournisseurs::enregistrer_ajustement_inventaire(conn!(base), sucre.0.clone(), depot.clone(), q, None, None),
            };
            assert!(r.is_err(), "{v:?} inventaire {q}");
        }
        let negatif = match v {
            Serveur => fournisseurs::enregistrer_entree_stock_sur_base(&mut base, sucre.0.clone(), None, 5.0, Some(-1), None, None),
            Fenetre => fournisseurs::enregistrer_entree_stock(conn!(base), sucre.0.clone(), None, 5.0, Some(-1), None, None),
        };
        assert!(negatif.is_err(), "{v:?} : prix d'achat negatif");
        assert_eq!(empreinte(&mut base), avant, "{v:?}");
    }
}

#[test]
fn un_achat_compte_le_sac_pour_ce_qu_il_contient() {
    for v in versions() {
        let mut base = base_avec_demo();
        let sac = sac_de_riz(&mut base);
        let depot = depot_defaut(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let l = vec![LigneAchat { article_id: sac.0.clone(), unite_vente_id: sac.1.clone(), quantite: 2.0, facteur: 1.0, prix_achat: 25_000 }];
        match v {
            Serveur => achats::enregistrer_achat_sur_base(&mut base, Some(f), None, l, Some("credit".into()), None, None, None, None, None),
            Fenetre => achats::enregistrer_achat(conn!(base), Some(f), None, l, Some("credit".into()), None, None, None, None, None),
        }
        .unwrap();
        assert_eq!(stock(&mut base, &sac.0, &depot), 300.0, "{v:?} : 200 + deux sacs de 50");
    }
}

#[test]
fn une_tva_de_1800_pour_cent_est_refusee() {
    for v in versions() {
        let mut base = base_avec_demo();
        let sucre = article_unite(&mut base, "Sucre");
        for taux in [18.0, -0.18, f64::NAN] {
            let r = match v {
                Serveur => chantiers::sauvegarder_tva_article_sur_base(&mut base, sucre.0.clone(), taux),
                Fenetre => chantiers::sauvegarder_tva_article(conn!(base), sucre.0.clone(), taux),
            };
            assert!(r.is_err(), "{v:?} {taux}");
        }
        let mut l = ligne(&sucre, 1.0);
        l.taux_tva = 18.0;
        let client = client_reel(&mut base);
        assert!(pieces::creer_piece_sur_base(&mut base, client, "devis".into(), vec![l], None, None, None, None, None, None).is_err());
    }
}

#[test]
fn tout_passe_le_detecteur() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let sac = sac_de_riz(&mut base);
    let fanta = caissier(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let l = LigneAchat { article_id: sac.0.clone(), unite_vente_id: sac.1.clone(), quantite: 2.0, facteur: 50.0, prix_achat: 25_000 };
    base.auditer(true);
    let faf = id(&achats::enregistrer_achat_sur_base(&mut base, Some(f.clone()), None, vec![l], Some("credit".into()), None, None, None, None, None).unwrap());
    argent::regler_dette_fournisseur_sur_base(&mut base, f, 1_000, "especes".into(), None, Some(faf)).unwrap();
    let _auteur = auteur::poser(&fanta);
    let x = Vente { mode: "credit", facteur: 50.0, reference: 35_400, pratique: 35_400, taux: 0.18, paye: Some(30_000), avoir: None };
    vendre(&mut base, Serveur, &sac, x).unwrap();
}
