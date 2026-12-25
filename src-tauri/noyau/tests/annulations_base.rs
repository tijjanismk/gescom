//! Lot 4 de la revue du 20/11/2026 (A1, A5, A7, B4, B5, B11) : un avoir
//! se consomme sur la vente qu'il paie, et une annulation rend ce qui a
//! ete verse, pas plus. Chaque scenario compte le stock, le tiroir, la
//! dette et l'avoir apres le geste, sur les deux moteurs et dans les
//! deux versions.
//!
//!   cargo test -p gescom-noyau --test annulations_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test annulations_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::achats::{self, LigneAchat, LigneRetourFournisseur};
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{avoirs, comptoir, creances, fournisseurs, parametres, pieces};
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

// ---------------------------------------------------------------------
//  Ce que la boutique constate
// ---------------------------------------------------------------------

/// Entrees moins sorties : ce que le livre de caisse dit.
fn tiroir(base: &mut Base) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT) FROM mouvement_caisse",
        &[],
    )
}

fn avoir_ouvert(base: &mut Base, client: &str) -> i64 {
    avoirs::total_avoirs_client_sur_base(base, client.into()).unwrap()
}

/// Vendu moins paye (tous modes) : ce que le client doit sur cette vente.
fn du(base: &mut Base, vente: &str) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE((SELECT SUM(prix_pratique * quantite) FROM ligne_vente WHERE vente_id = ?1), 0)
              - COALESCE((SELECT SUM(montant) FROM paiement WHERE vente_id = ?1), 0) AS BIGINT)",
        &parametres![vente],
    )
}

fn statut_vente(base: &mut Base, vente: &str) -> String {
    base.lire_une("SELECT statut FROM vente WHERE id = ?1", &parametres![vente], |r| r.get::<String>(0)).unwrap().unwrap()
}

fn sucre_en_stock(base: &mut Base) -> f64 {
    let sucre = article_unite(base, "Sucre");
    let depot = depot_defaut(base);
    stock(base, &sucre.0, &depot)
}

// ---------------------------------------------------------------------
//  Les gestes
// ---------------------------------------------------------------------

/// Une vente de sucre. `paye` : None = a credit, Some = ce qui est verse.
fn vendre(base: &mut Base, client: &str, quantite: f64, paye: Option<i64>) -> (String, String) {
    let depot = depot_defaut(base);
    let sucre = article_unite(base, "Sucre");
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
    let v = argent::creer_vente_sur_base(
        base, client.into(), depot, if paye.is_some() { "comptant" } else { "credit" }.into(),
        vec![l], None, paye, paye.map(|_| "especes".into()), None,
    )
    .expect("vente");
    let vente = v["vente_id"].as_str().unwrap().to_string();
    let ligne = base
        .lire_une("SELECT id FROM ligne_vente WHERE vente_id = ?1", &parametres![vente.clone()], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    (vente, ligne)
}

fn accorder(base: &mut Base, client: &str, montant: i64) {
    avoirs::accorder_avoir_client_sur_base(base, client.into(), montant, "geste commercial".into(), None).expect("avoir accordé");
}

fn appliquer(base: &mut Base, v: V, vente: &str, client: &str, montant: i64) -> Result<i64, String> {
    match v {
        Serveur => avoirs::appliquer_avoir_vente_sur_base(base, vente.into(), client.into(), montant),
        Fenetre => avoirs::appliquer_avoir_vente(conn!(base), vente.into(), client.into(), montant),
    }
}

/// Annule le dernier reglement de ce mode.
fn annuler_reglement(base: &mut Base, v: V, vente: &str, mode: &str, rembourse: bool) -> Result<Value, String> {
    let dossier = base.dossier().to_string();
    let p = base
        .lire_une(
            "SELECT id FROM paiement WHERE vente_id = ?1 AND mode = ?2 AND annule_paiement_id IS NULL AND dossier_id = ?3
             ORDER BY cree_le DESC",
            &parametres![vente, mode, dossier],
            |r| r.get::<String>(0),
        )
        .unwrap()
        .expect("un règlement");
    match v {
        Serveur => creances::annuler_reglement_sur_base(base, p, "erreur".into(), rembourse, None),
        Fenetre => creances::annuler_reglement(conn!(base), p, "erreur".into(), rembourse, None),
    }
}

fn rendre(base: &mut Base, v: V, vente: &str, ligne: &str, quantite: f64, mode: &str) -> Value {
    let (vente, ligne, mode) = (vente.to_string(), ligne.to_string(), mode.to_string());
    match v {
        Serveur => retours::enregistrer_retour_sur_base(base, vente, ligne, quantite, mode, None, None, None, None, None, None),
        Fenetre => retours::enregistrer_retour(conn!(base), vente, ligne, quantite, mode, None, None, None, None, None, None),
    }
    .expect("retour")
}

/// Rend tout le sucre, prend 1 kg de riz ; `reliquat` : ce que le vendeur
/// a choisi pour la difference.
fn echanger(base: &mut Base, v: V, vente: &str, ligne: &str, quantite: f64, reliquat: Option<&str>) -> Value {
    let riz = article_unite(base, "Riz local");
    let r = reliquat.map(str::to_string);
    match v {
        Serveur => retours::enregistrer_retour_sur_base(
            base, vente.into(), ligne.into(), quantite, "echange".into(), None,
            Some(riz.0), Some(riz.1), Some(1.0), r, None,
        ),
        Fenetre => retours::enregistrer_retour(
            conn!(base), vente.into(), ligne.into(), quantite, "echange".into(), None,
            Some(riz.0), Some(riz.1), Some(1.0), r, None,
        ),
    }
    .expect("échange")
}

fn acheter(base: &mut Base, f: &str, quantite: f64, mode: &str, acompte: Option<i64>) -> String {
    let sucre = article_unite(base, "Sucre");
    let l = LigneAchat { article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: sucre.2, prix_achat: 500 };
    let paie = (mode == "comptant" || acompte.is_some()).then(|| "especes".to_string());
    id(&achats::enregistrer_achat_sur_base(base, Some(f.into()), None, vec![l], Some(mode.into()), paie, acompte, None, None, None)
        .expect("achat"))
}

fn rendre_au_fournisseur(base: &mut Base, v: V, f: &str, faf: &str, quantite: f64) {
    let sucre = article_unite(base, "Sucre");
    let l = vec![LigneRetourFournisseur { article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: sucre.2, prix_achat: 500 }];
    match v {
        Serveur => achats::enregistrer_retour_fournisseur_sur_base(base, f.into(), None, l, Some(faf.into()), None, None, None, None),
        Fenetre => achats::enregistrer_retour_fournisseur(conn!(base), f.into(), None, l, Some(faf.into()), None, None, None, None),
    }
    .expect("retour fournisseur");
}

fn annuler_achat(base: &mut Base, v: V, faf: &str, mode: &str) -> Result<Value, String> {
    let (m, e) = (Some(mode.to_string()), (mode == "remboursement").then(|| "especes".to_string()));
    match v {
        Serveur => achats::annuler_facture_fournisseur_par_avoir_sur_base(base, faf.into(), m, e, None, None),
        Fenetre => achats::annuler_facture_fournisseur_par_avoir(conn!(base), faf.into(), m, e, None, None),
    }
}

/// La dette du fournisseur, par les trois lectures : le releve (par
/// piece), la liste et la fiche (par fournisseur). Elles doivent dire le
/// meme chiffre.
fn dette(base: &mut Base, v: V, f: &str) -> i64 {
    let (releve, liste, fiche) = match v {
        Serveur => (
            fournisseurs::lire_etat_dette_fournisseur_sur_base(base, f.into()).unwrap(),
            fournisseurs::lire_fournisseurs_avec_dettes_sur_base(base).unwrap(),
            fournisseurs::lire_fiche_fournisseur_sur_base(base, f.into()).unwrap(),
        ),
        Fenetre => (
            fournisseurs::lire_etat_dette_fournisseur(conn!(base), f.into()).unwrap(),
            fournisseurs::lire_fournisseurs_avec_dettes(conn!(base)).unwrap(),
            fournisseurs::lire_fiche_fournisseur(conn!(base), f.into()).unwrap(),
        ),
    };
    let releve = releve["total_du"].as_i64().unwrap();
    let liste = liste.iter().find(|x| x["id"] == f).unwrap()["dette"].as_i64().unwrap();
    let fiche = fiche["stats"]["dette"].as_i64().or(fiche["dette"].as_i64()).expect("la dette de la fiche");
    assert_eq!((liste, fiche), (releve, releve), "{v:?} : les trois lectures se contredisent (relevé {releve})");
    releve
}

// ---------------------------------------------------------------------
//  A1 — un avoir se consomme sur la vente qu'il paie
// ---------------------------------------------------------------------

#[test]
fn un_avoir_ne_paie_pas_plus_que_la_vente_ne_doit() {
    for v in versions() {
        let mut base = base_avec_demo();
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        accorder(&mut base, &client, 5 * p);
        let (vente, _) = vendre(&mut base, &client, 1.0, None);
        assert_eq!(appliquer(&mut base, v, &vente, &client, 5 * p).unwrap(), p, "{v:?}");
        assert_eq!((du(&mut base, &vente), avoir_ouvert(&mut base, &client)), (0, 4 * p), "{v:?} : le reste de l'avoir reste au client");
        // La vente soldee ne prend plus rien.
        assert_eq!(appliquer(&mut base, v, &vente, &client, p).unwrap(), 0, "{v:?}");
        assert_eq!(avoir_ouvert(&mut base, &client), 4 * p, "{v:?}");
    }
}

#[test]
fn l_avoir_de_l_un_ne_paie_pas_la_vente_de_l_autre() {
    for v in versions() {
        let mut base = base_avec_demo();
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        accorder(&mut base, &client, p);
        let autre = autre_client(&mut base);
        let (vente, _) = vendre(&mut base, &autre, 1.0, None);
        assert!(appliquer(&mut base, v, &vente, &client, p).is_err(), "{v:?}");
        assert!(appliquer(&mut base, v, "vente-inconnue", &client, p).is_err(), "{v:?}");
        // Une vente annulee ne doit rien.
        let (annulee, _) = vendre(&mut base, &client, 1.0, None);
        base.executer("UPDATE vente SET statut = 'annulee' WHERE id = ?1", &parametres![annulee.clone()]).unwrap();
        assert!(appliquer(&mut base, v, &annulee, &client, p).is_err(), "{v:?}");
        assert_eq!((du(&mut base, &vente), avoir_ouvert(&mut base, &client)), (p, p), "{v:?} : rien n'a bougé");
    }
}

fn autre_client(base: &mut Base) -> String {
    let c = comptoir::creer_client_rapide_sur(base, "Awa Traore".into(), None).expect("second client");
    c["id"].as_str().unwrap().to_string()
}

// ---------------------------------------------------------------------
//  A5 — annuler un reglement par avoir rend l'avoir
// ---------------------------------------------------------------------

#[test]
fn annuler_un_reglement_par_avoir_rend_l_avoir() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        accorder(&mut base, &client, 2 * p);
        let (vente, _) = vendre(&mut base, &client, 2.0, None);
        appliquer(&mut base, v, &vente, &client, 2 * p).unwrap();
        assert_eq!(avoir_ouvert(&mut base, &client), 0);
        let r = annuler_reglement(&mut base, v, &vente, "avoir", false).unwrap();
        assert_eq!(r["avoir_rendu"], 2 * p, "{v:?}");
        assert_eq!((du(&mut base, &vente), avoir_ouvert(&mut base, &client), tiroir(&mut base)), (2 * p, 2 * p, 0), "{v:?}");
        assert_eq!(statut_vente(&mut base, &vente), "creance_ouverte", "{v:?}");
    }
}

#[test]
fn annuler_un_reglement_ne_rend_pas_deux_fois_ce_qu_un_retour_a_rendu() {
    for v in versions() {
        // Paye par avoir, marchandise rendue : l'avoir est deja revenu.
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        accorder(&mut base, &client, 2 * p);
        let (vente, ligne) = vendre(&mut base, &client, 2.0, None);
        appliquer(&mut base, v, &vente, &client, 2 * p).unwrap();
        rendre(&mut base, v, &vente, &ligne, 2.0, "remboursement");
        assert_eq!(avoir_ouvert(&mut base, &client), 2 * p, "{v:?} : le retour rend l'avoir (D15)");
        let e = annuler_reglement(&mut base, v, &vente, "avoir", false).unwrap_err();
        assert!(e.contains("retour"), "{v:?} : {e}");
        assert_eq!(avoir_ouvert(&mut base, &client), 2 * p, "{v:?}");

        // Pareil en especes, quand l'annulation rembourse.
        let (vente, ligne) = vendre(&mut base, &client, 2.0, Some(2 * p));
        rendre(&mut base, v, &vente, &ligne, 2.0, "remboursement");
        assert_eq!(tiroir(&mut base), 0);
        assert!(annuler_reglement(&mut base, v, &vente, "especes", true).is_err(), "{v:?}");
        assert_eq!(tiroir(&mut base), 0, "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  A7 — l'echange eteint d'abord la dette
// ---------------------------------------------------------------------

#[test]
fn un_echange_sur_une_vente_impayee_ne_rend_rien() {
    for v in versions() {
        for reliquat in ["remboursement", "avoir"] {
            let mut base = base_avec_demo();
            ouvrir_caisse(&mut base);
            let client = client_reel(&mut base);
            let riz = article_unite(&mut base, "Riz local").3;
            let (vente, ligne) = vendre(&mut base, &client, 3.0, None);
            let r = echanger(&mut base, v, &vente, &ligne, 3.0, Some(reliquat));
            assert_eq!(
                (tiroir(&mut base), avoir_ouvert(&mut base, &client), du(&mut base, &vente)),
                (0, 0, riz),
                "{v:?}, {reliquat} : il ne doit plus que le riz"
            );
            assert!(r["part_creance"].as_i64().unwrap() > 0, "{v:?} : l'écran le dit");
        }
    }
}

#[test]
fn un_echange_sur_une_vente_payee_en_partie_ne_rend_que_le_trop_verse() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let (p, riz) = (article_unite(&mut base, "Sucre").3, article_unite(&mut base, "Riz local").3);
        assert!(p > riz, "la démo a changé");
        let (vente, ligne) = vendre(&mut base, &client, 3.0, None);
        creances::regler_creance_sur_base(&mut base, vente.clone(), p, "especes".into(), None).unwrap();
        echanger(&mut base, v, &vente, &ligne, 3.0, Some("remboursement"));
        // Verse p, reparti avec 1 kg de riz : on lui rend la difference.
        assert_eq!((tiroir(&mut base), avoir_ouvert(&mut base, &client), du(&mut base, &vente)), (riz, 0, 0), "{v:?}");
        assert_eq!(statut_vente(&mut base, &vente), "payee", "{v:?}");
    }
}

#[test]
fn l_echange_groupe_suit_la_meme_regle() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let (p, riz) = (article_unite(&mut base, "Sucre").3, article_unite(&mut base, "Riz local"));
    let (vente, ligne) = vendre(&mut base, &client, 3.0, None);
    let r = retours::enregistrer_retour_groupe_sur_base(
        &mut base, vente.clone(), vec![ArticleRendu { ligne_vente_id: ligne, quantite: 3.0 }], "echange".into(), None,
        vec![ArticlePris { article_id: riz.0, unite_vente_id: riz.1, quantite: 1.0 }], Some("remboursement".into()), None,
    )
    .unwrap();
    assert_eq!((r["part_creance"].as_i64(), r["reliquat"].as_i64()), (Some(3 * p - riz.3), Some(0)), "{r}");
    assert_eq!((tiroir(&mut base), du(&mut base, &vente)), (0, riz.3));
}

// ---------------------------------------------------------------------
//  B11 — annuler une facture client rend ce qui a ete verse
// ---------------------------------------------------------------------

fn facture_a_credit(base: &mut Base, client: &str, quantite: f64, acompte: i64) -> (String, String, String) {
    let sucre = article_unite(base, "Sucre");
    let fac = id(&pieces::creer_piece_sur_base(base, client.into(), "facture".into(), vec![ligne(&sucre, quantite)], None, None, None, None, None, None)
        .expect("facture"));
    argent::valider_facture_sur_base(base, fac.clone(), "credit".into(), Some("especes".into()), Some(acompte), None).expect("valider");
    let (vente, l) = base
        .lire_une(
            "SELECT v.id, lv.id FROM vente v JOIN ligne_vente lv ON lv.vente_id = v.id WHERE v.piece_id = ?1",
            &parametres![fac.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
        )
        .unwrap()
        .unwrap();
    (fac, vente, l)
}

fn annuler_facture(base: &mut Base, v: V, fac: &str, mode: &str) -> Value {
    match v {
        Serveur => pieces::annuler_facture_par_avoir_sur_base(base, fac.into(), Some(mode.into()), None, None),
        Fenetre => pieces::annuler_facture_par_avoir(conn!(base), fac.into(), Some(mode.into()), None, None),
    }
    .expect("annuler la facture")
}

#[test]
fn annuler_une_facture_ne_rembourse_que_l_argent_verse() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        let avant = sucre_en_stock(&mut base);
        // 3 kg, 1 kg paye, 1 kg rendu (la dette baisse, rien ne sort).
        let (fac, vente, l) = facture_a_credit(&mut base, &client, 3.0, p);
        rendre(&mut base, v, &vente, &l, 1.0, "remboursement");
        assert_eq!((tiroir(&mut base), du(&mut base, &vente)), (p, p), "{v:?}");
        let r = annuler_facture(&mut base, v, &fac, "remboursement");
        assert_eq!(r["acompte"], p, "{v:?}");
        assert_eq!((tiroir(&mut base), avoir_ouvert(&mut base, &client)), (0, 0), "{v:?} : il avait versé {p}");
        assert_eq!(sucre_en_stock(&mut base), avant, "{v:?}");
    }
}

#[test]
fn annuler_une_facture_ne_rend_pas_ce_qu_un_retour_a_deja_rendu() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        // 3 kg payes, 1 kg rendu contre especes : reste 2 kg a rendre.
        let (fac, vente, l) = facture_a_credit(&mut base, &client, 3.0, 3 * p);
        rendre(&mut base, v, &vente, &l, 1.0, "remboursement");
        assert_eq!(tiroir(&mut base), 2 * p);
        annuler_facture(&mut base, v, &fac, "remboursement");
        assert_eq!(tiroir(&mut base), 0, "{v:?} : jamais plus que versé");
    }
}

#[test]
fn annuler_une_facture_reglee_par_avoir_rend_l_avoir() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        accorder(&mut base, &client, p);
        let (fac, vente, _) = facture_a_credit(&mut base, &client, 3.0, p);
        appliquer(&mut base, v, &vente, &client, p).unwrap();
        annuler_facture(&mut base, v, &fac, "remboursement");
        assert_eq!((tiroir(&mut base), avoir_ouvert(&mut base, &client)), (0, p), "{v:?} : l'argent en argent, l'avoir en avoir (D15)");
    }
}

// ---------------------------------------------------------------------
//  B4, B5 — annuler un achat
// ---------------------------------------------------------------------

#[test]
fn annuler_un_achat_impaye_n_efface_que_sa_dette() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let avant = sucre_en_stock(&mut base);
        acheter(&mut base, &f, 20.0, "credit", None); // 10 000, reste du
        let faf = acheter(&mut base, &f, 10.0, "credit", None); // 5 000
        assert_eq!(dette(&mut base, v, &f), 15_000);
        // Rien n'a ete paye : le fournisseur n'a rien a rembourser.
        let e = annuler_achat(&mut base, v, &faf, "remboursement").unwrap_err();
        assert!(e.contains("payé"), "{v:?} : {e}");
        assert_eq!((tiroir(&mut base), dette(&mut base, v, &f), sucre_en_stock(&mut base)), (0, 15_000, avant + 30.0), "{v:?}");

        annuler_achat(&mut base, v, &faf, "avoir").unwrap();
        assert_eq!(statut_piece(&mut base, &faf), "annule", "{v:?}");
        assert_eq!(dette(&mut base, v, &f), 10_000, "{v:?} : l'autre facture reste due en entier");
        assert_eq!(sucre_en_stock(&mut base), avant + 20.0, "{v:?}");
    }
}

#[test]
fn annuler_un_achat_paye_laisse_ce_que_le_fournisseur_doit() {
    for v in versions() {
        for (mode, du_attendu) in [("avoir", 5_000), ("remboursement", 10_000)] {
            let mut base = base_avec_demo();
            ouvrir_caisse(&mut base);
            let f = fournisseur(&mut base, "Grossiste");
            acheter(&mut base, &f, 20.0, "credit", None);
            let faf = acheter(&mut base, &f, 10.0, "comptant", None);
            let sorti = tiroir(&mut base);
            assert_eq!((sorti, dette(&mut base, v, &f)), (-5_000, 10_000));
            annuler_achat(&mut base, v, &faf, mode).unwrap();
            let rentre = if mode == "avoir" { 0 } else { 5_000 };
            assert_eq!((tiroir(&mut base) - sorti, dette(&mut base, v, &f)), (rentre, du_attendu), "{v:?}, {mode}");
        }
    }
}

#[test]
fn annuler_un_achat_paye_en_partie_ne_rend_que_l_acompte() {
    for v in versions() {
        for (mode, du_attendu) in [("avoir", 8_000), ("remboursement", 10_000)] {
            let mut base = base_avec_demo();
            ouvrir_caisse(&mut base);
            let f = fournisseur(&mut base, "Grossiste");
            acheter(&mut base, &f, 20.0, "credit", None);
            let faf = acheter(&mut base, &f, 10.0, "credit", Some(2_000));
            assert_eq!(dette(&mut base, v, &f), 13_000);
            annuler_achat(&mut base, v, &faf, mode).unwrap();
            let rentre = if mode == "avoir" { -2_000 } else { 0 };
            assert_eq!((tiroir(&mut base), dette(&mut base, v, &f)), (rentre, du_attendu), "{v:?}, {mode}");
        }
    }
}

#[test]
fn annuler_un_achat_ne_ressort_pas_ce_qui_est_deja_rendu() {
    for v in versions() {
        for (mode, du_attendu) in [("credit", 10_000), ("comptant", 5_000)] {
            let mut base = base_avec_demo();
            ouvrir_caisse(&mut base);
            let f = fournisseur(&mut base, "Grossiste");
            let avant = sucre_en_stock(&mut base);
            acheter(&mut base, &f, 20.0, "credit", None);
            let faf = acheter(&mut base, &f, 10.0, mode, None);
            rendre_au_fournisseur(&mut base, v, &f, &faf, 3.0);
            let r = annuler_achat(&mut base, v, &faf, "avoir").unwrap();
            assert_eq!(r["total"], 3_500, "{v:?}, {mode} : 7 sacs, pas 10");
            assert_eq!(sucre_en_stock(&mut base), avant + 20.0, "{v:?}, {mode}");
            assert_eq!(dette(&mut base, v, &f), du_attendu, "{v:?}, {mode}");
            // Et une seconde annulation ne ressort rien.
            assert!(annuler_achat(&mut base, v, &faf, "avoir").is_err(), "{v:?}, {mode}");
            assert_eq!((sucre_en_stock(&mut base), dette(&mut base, v, &f)), (avant + 20.0, du_attendu), "{v:?}, {mode}");
        }
    }
}

#[test]
fn tout_passe_le_detecteur() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let p = article_unite(&mut base, "Sucre").3;
    accorder(&mut base, &client, 2 * p);
    let (credit, _) = vendre(&mut base, &client, 2.0, None);
    let (impayee, l) = vendre(&mut base, &client, 3.0, None);
    let (fac, vente, lf) = facture_a_credit(&mut base, &client, 3.0, p);
    let faf = acheter(&mut base, &f, 10.0, "credit", Some(2_000));
    base.auditer(true);
    appliquer(&mut base, Serveur, &credit, &client, 2 * p).expect("appliquer");
    annuler_reglement(&mut base, Serveur, &credit, "avoir", false).expect("annuler le règlement");
    echanger(&mut base, Serveur, &impayee, &l, 3.0, Some("remboursement"));
    rendre(&mut base, Serveur, &vente, &lf, 1.0, "remboursement");
    annuler_facture(&mut base, Serveur, &fac, "remboursement");
    rendre_au_fournisseur(&mut base, Serveur, &f, &faf, 3.0);
    annuler_achat(&mut base, Serveur, &faf, "avoir").expect("annuler l'achat");
    dette(&mut base, Serveur, &f);
}
