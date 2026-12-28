//! Lot 4 de la revue du 20/11/2026 (A1, A5, A7, B4, B5, B11) : un avoir
//! se consomme sur la vente qu'il paie, et une annulation rend ce qui a
//! ete verse, pas plus. Chaque scenario compte le stock, le tiroir, la
//! dette et l'avoir apres le geste, sur les deux moteurs.
//!
//!   cargo test -p gescom-noyau --test annulations_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test annulations_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::achats::{self, LigneAchat, LigneRetourFournisseur};
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{avoirs, chantiers, comptoir, creances, fournisseurs, parametres, pieces};
use serde_json::Value;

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

fn appliquer(base: &mut Base, vente: &str, client: &str, montant: i64) -> Result<i64, String> {
    avoirs::appliquer_avoir_vente_sur_base(base, vente.into(), client.into(), montant)
}

/// Annule le dernier reglement de ce mode.
fn annuler_reglement(base: &mut Base, vente: &str, mode: &str, rembourse: bool) -> Result<Value, String> {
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
    creances::annuler_reglement_sur_base(base, p, "erreur".into(), rembourse, None)
}

fn rendre(base: &mut Base, vente: &str, ligne: &str, quantite: f64, mode: &str) -> Value {
    let (vente, ligne, mode) = (vente.to_string(), ligne.to_string(), mode.to_string());
    retours::enregistrer_retour_sur_base(base, vente, ligne, quantite, mode, None, None, None, None, None, None)
    .expect("retour")
}

/// Rend tout le sucre, prend 1 kg de riz ; `reliquat` : ce que le vendeur
/// a choisi pour la difference.
fn echanger(base: &mut Base, vente: &str, ligne: &str, quantite: f64, reliquat: Option<&str>) -> Value {
    let riz = article_unite(base, "Riz local");
    let r = reliquat.map(str::to_string);
    retours::enregistrer_retour_sur_base(
        base, vente.into(), ligne.into(), quantite, "echange".into(), None,
        Some(riz.0), Some(riz.1), Some(1.0), r, None,
    )
    .expect("échange")
}

fn acheter(base: &mut Base, f: &str, quantite: f64, mode: &str, acompte: Option<i64>) -> String {
    let sucre = article_unite(base, "Sucre");
    let l = LigneAchat { article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: sucre.2, prix_achat: 500 };
    let paie = (mode == "comptant" || acompte.is_some()).then(|| "especes".to_string());
    id(&achats::enregistrer_achat_sur_base(base, Some(f.into()), None, vec![l], Some(mode.into()), paie, acompte, None, None, None)
        .expect("achat"))
}

fn rendre_au_fournisseur(base: &mut Base, f: &str, faf: &str, quantite: f64) {
    let sucre = article_unite(base, "Sucre");
    let l = vec![LigneRetourFournisseur { article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: sucre.2, prix_achat: 500 }];
    achats::enregistrer_retour_fournisseur_sur_base(base, f.into(), None, l, Some(faf.into()), None, None, None, None)
    .expect("retour fournisseur");
}

fn annuler_achat(base: &mut Base, faf: &str, mode: &str) -> Result<Value, String> {
    let (m, e) = (Some(mode.to_string()), (mode == "remboursement").then(|| "especes".to_string()));
    achats::annuler_facture_fournisseur_par_avoir_sur_base(base, faf.into(), m, e, None, None)
}

/// La dette du fournisseur, par les trois lectures : le releve (par
/// piece), la liste et la fiche (par fournisseur). Elles doivent dire le
/// meme chiffre.
fn dette(base: &mut Base, f: &str) -> i64 {
    let (releve, liste, fiche) = (
        fournisseurs::lire_etat_dette_fournisseur_sur_base(base, f.into()).unwrap(),
        fournisseurs::lire_fournisseurs_avec_dettes_sur_base(base).unwrap(),
        fournisseurs::lire_fiche_fournisseur_sur_base(base, f.into()).unwrap(),
    );
    let releve = releve["total_du"].as_i64().unwrap();
    let liste = liste.iter().find(|x| x["id"] == f).unwrap()["dette"].as_i64().unwrap();
    let fiche = fiche["stats"]["dette"].as_i64().or(fiche["dette"].as_i64()).expect("la dette de la fiche");
    assert_eq!((liste, fiche), (releve, releve), "les trois lectures se contredisent (relevé {releve})");
    releve
}

// ---------------------------------------------------------------------
//  A1 — un avoir se consomme sur la vente qu'il paie
// ---------------------------------------------------------------------

#[test]
fn un_avoir_ne_paie_pas_plus_que_la_vente_ne_doit() {
    let mut base = base_avec_demo();
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    accorder(&mut base, &client, 5 * p);
    let (vente, _) = vendre(&mut base, &client, 1.0, None);
    assert_eq!(appliquer(&mut base, &vente, &client, 5 * p).unwrap(), p);
    assert_eq!((du(&mut base, &vente), avoir_ouvert(&mut base, &client)), (0, 4 * p), "le reste de l'avoir reste au client");
    // La vente soldee ne prend plus rien.
    assert_eq!(appliquer(&mut base, &vente, &client, p).unwrap(), 0);
    assert_eq!(avoir_ouvert(&mut base, &client), 4 * p);
}

#[test]
fn l_avoir_de_l_un_ne_paie_pas_la_vente_de_l_autre() {
    let mut base = base_avec_demo();
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    accorder(&mut base, &client, p);
    let autre = autre_client(&mut base);
    let (vente, _) = vendre(&mut base, &autre, 1.0, None);
    assert!(appliquer(&mut base, &vente, &client, p).is_err());
    assert!(appliquer(&mut base, "vente-inconnue", &client, p).is_err());
    // Une vente annulee ne doit rien.
    let (annulee, _) = vendre(&mut base, &client, 1.0, None);
    base.executer("UPDATE vente SET statut = 'annulee' WHERE id = ?1", &parametres![annulee.clone()]).unwrap();
    assert!(appliquer(&mut base, &annulee, &client, p).is_err());
    assert_eq!((du(&mut base, &vente), avoir_ouvert(&mut base, &client)), (p, p), "rien n'a bougé");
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
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    accorder(&mut base, &client, 2 * p);
    let (vente, _) = vendre(&mut base, &client, 2.0, None);
    appliquer(&mut base, &vente, &client, 2 * p).unwrap();
    assert_eq!(avoir_ouvert(&mut base, &client), 0);
    let r = annuler_reglement(&mut base, &vente, "avoir", false).unwrap();
    assert_eq!(r["avoir_rendu"], 2 * p);
    assert_eq!((du(&mut base, &vente), avoir_ouvert(&mut base, &client), tiroir(&mut base)), (2 * p, 2 * p, 0));
    assert_eq!(statut_vente(&mut base, &vente), "creance_ouverte");
}

#[test]
fn annuler_un_reglement_ne_rend_pas_deux_fois_ce_qu_un_retour_a_rendu() {
    // Paye par avoir, marchandise rendue : l'avoir est deja revenu.
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    accorder(&mut base, &client, 2 * p);
    let (vente, ligne) = vendre(&mut base, &client, 2.0, None);
    appliquer(&mut base, &vente, &client, 2 * p).unwrap();
    rendre(&mut base, &vente, &ligne, 2.0, "remboursement");
    assert_eq!(avoir_ouvert(&mut base, &client), 2 * p, "le retour rend l'avoir (D15)");
    let e = annuler_reglement(&mut base, &vente, "avoir", false).unwrap_err();
    assert!(e.contains("retour"), "{e}");
    assert_eq!(avoir_ouvert(&mut base, &client), 2 * p);

    // Pareil en especes, quand l'annulation rembourse.
    let (vente, ligne) = vendre(&mut base, &client, 2.0, Some(2 * p));
    rendre(&mut base, &vente, &ligne, 2.0, "remboursement");
    assert_eq!(tiroir(&mut base), 0);
    assert!(annuler_reglement(&mut base, &vente, "especes", true).is_err());
    assert_eq!(tiroir(&mut base), 0);
}

// ---------------------------------------------------------------------
//  A7 — l'echange eteint d'abord la dette
// ---------------------------------------------------------------------

/// Ce que doit le client, toutes ses ventes : depuis D75, la dette passe de
/// l'article rendu a l'article pris, qui a sa propre vente.
fn du_en_tout(base: &mut Base, client: &str) -> i64 {
    let ventes: Vec<String> = base
        .lire_plusieurs("SELECT id FROM vente WHERE client_id = ?1", &parametres![client], |r| r.get::<String>(0))
        .unwrap();
    ventes.iter().map(|v| du(base, v)).sum()
}

#[test]
fn un_echange_sur_une_vente_impayee_ne_rend_rien() {
    for reliquat in ["remboursement", "avoir"] {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let riz = article_unite(&mut base, "Riz local").3;
        let (vente, ligne) = vendre(&mut base, &client, 3.0, None);
        let r = echanger(&mut base, &vente, &ligne, 3.0, Some(reliquat));
        assert_eq!(
            (tiroir(&mut base), avoir_ouvert(&mut base, &client), du_en_tout(&mut base, &client)),
            (0, 0, riz),
            "{reliquat} : il ne doit plus que le riz"
        );
        assert!(r["part_creance"].as_i64().unwrap() > 0, "l'écran le dit");
    }
}

#[test]
fn un_echange_sur_une_vente_payee_en_partie_ne_rend_que_le_trop_verse() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let (p, riz) = (article_unite(&mut base, "Sucre").3, article_unite(&mut base, "Riz local").3);
    assert!(p > riz, "la démo a changé");
    let (vente, ligne) = vendre(&mut base, &client, 3.0, None);
    creances::regler_creance_sur_base(&mut base, vente.clone(), p, "especes".into(), None).unwrap();
    echanger(&mut base, &vente, &ligne, 3.0, Some("remboursement"));
    // Verse p, reparti avec 1 kg de riz : on lui rend la difference.
    assert_eq!((tiroir(&mut base), avoir_ouvert(&mut base, &client), du(&mut base, &vente)), (riz, 0, 0));
    assert_eq!(statut_vente(&mut base, &vente), "payee");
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
    assert_eq!((tiroir(&mut base), du_en_tout(&mut base, &client)), (0, riz.3));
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

fn annuler_facture(base: &mut Base, fac: &str, mode: &str) -> Value {
    pieces::annuler_facture_par_avoir_sur_base(base, fac.into(), Some(mode.into()), None, None)
    .expect("annuler la facture")
}

#[test]
fn annuler_une_facture_ne_rembourse_que_l_argent_verse() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    let avant = sucre_en_stock(&mut base);
    // 3 kg, 1 kg paye, 1 kg rendu (la dette baisse, rien ne sort).
    let (fac, vente, l) = facture_a_credit(&mut base, &client, 3.0, p);
    rendre(&mut base, &vente, &l, 1.0, "remboursement");
    assert_eq!((tiroir(&mut base), du(&mut base, &vente)), (p, p));
    let r = annuler_facture(&mut base, &fac, "remboursement");
    assert_eq!(r["acompte"], p);
    assert_eq!((tiroir(&mut base), avoir_ouvert(&mut base, &client)), (0, 0), "il avait versé {p}");
    assert_eq!(sucre_en_stock(&mut base), avant);
}

#[test]
fn annuler_une_facture_ne_rend_pas_ce_qu_un_retour_a_deja_rendu() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    // 3 kg payes, 1 kg rendu contre especes : reste 2 kg a rendre.
    let (fac, vente, l) = facture_a_credit(&mut base, &client, 3.0, 3 * p);
    rendre(&mut base, &vente, &l, 1.0, "remboursement");
    assert_eq!(tiroir(&mut base), 2 * p);
    annuler_facture(&mut base, &fac, "remboursement");
    assert_eq!(tiroir(&mut base), 0, "jamais plus que versé");
}

#[test]
fn annuler_une_facture_reglee_par_avoir_rend_l_avoir() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    accorder(&mut base, &client, p);
    let (fac, vente, _) = facture_a_credit(&mut base, &client, 3.0, p);
    appliquer(&mut base, &vente, &client, p).unwrap();
    annuler_facture(&mut base, &fac, "remboursement");
    assert_eq!((tiroir(&mut base), avoir_ouvert(&mut base, &client)), (0, p), "l'argent en argent, l'avoir en avoir (D15)");
}

// ---------------------------------------------------------------------
//  B4, B5 — annuler un achat
// ---------------------------------------------------------------------

#[test]
fn annuler_un_achat_impaye_n_efface_que_sa_dette() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let avant = sucre_en_stock(&mut base);
    acheter(&mut base, &f, 20.0, "credit", None); // 10 000, reste du
    let faf = acheter(&mut base, &f, 10.0, "credit", None); // 5 000
    assert_eq!(dette(&mut base, &f), 15_000);
    // Rien n'a ete paye : le fournisseur n'a rien a rembourser.
    let e = annuler_achat(&mut base, &faf, "remboursement").unwrap_err();
    assert!(e.contains("payé"), "{e}");
    assert_eq!((tiroir(&mut base), dette(&mut base, &f), sucre_en_stock(&mut base)), (0, 15_000, avant + 30.0));

    annuler_achat(&mut base, &faf, "avoir").unwrap();
    assert_eq!(statut_piece(&mut base, &faf), "annule");
    assert_eq!(dette(&mut base, &f), 10_000, "l'autre facture reste due en entier");
    assert_eq!(sucre_en_stock(&mut base), avant + 20.0);
}

#[test]
fn annuler_un_achat_paye_laisse_ce_que_le_fournisseur_doit() {
    for (mode, du_attendu) in [("avoir", 5_000), ("remboursement", 10_000)] {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        acheter(&mut base, &f, 20.0, "credit", None);
        let faf = acheter(&mut base, &f, 10.0, "comptant", None);
        let sorti = tiroir(&mut base);
        assert_eq!((sorti, dette(&mut base, &f)), (-5_000, 10_000));
        annuler_achat(&mut base, &faf, mode).unwrap();
        let rentre = if mode == "avoir" { 0 } else { 5_000 };
        assert_eq!((tiroir(&mut base) - sorti, dette(&mut base, &f)), (rentre, du_attendu), "{mode}");
    }
}

#[test]
fn annuler_un_achat_paye_en_partie_ne_rend_que_l_acompte() {
    for (mode, du_attendu) in [("avoir", 8_000), ("remboursement", 10_000)] {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        acheter(&mut base, &f, 20.0, "credit", None);
        let faf = acheter(&mut base, &f, 10.0, "credit", Some(2_000));
        assert_eq!(dette(&mut base, &f), 13_000);
        annuler_achat(&mut base, &faf, mode).unwrap();
        let rentre = if mode == "avoir" { -2_000 } else { 0 };
        assert_eq!((tiroir(&mut base), dette(&mut base, &f)), (rentre, du_attendu), "{mode}");
    }
}

#[test]
fn annuler_un_achat_ne_ressort_pas_ce_qui_est_deja_rendu() {
    for (mode, du_attendu) in [("credit", 10_000), ("comptant", 5_000)] {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let avant = sucre_en_stock(&mut base);
        acheter(&mut base, &f, 20.0, "credit", None);
        let faf = acheter(&mut base, &f, 10.0, mode, None);
        rendre_au_fournisseur(&mut base, &f, &faf, 3.0);
        let r = annuler_achat(&mut base, &faf, "avoir").unwrap();
        assert_eq!(r["total"], 3_500, "{mode} : 7 sacs, pas 10");
        assert_eq!(sucre_en_stock(&mut base), avant + 20.0, "{mode}");
        assert_eq!(dette(&mut base, &f), du_attendu, "{mode}");
        // Et une seconde annulation ne ressort rien.
        assert!(annuler_achat(&mut base, &faf, "avoir").is_err(), "{mode}");
        assert_eq!((sucre_en_stock(&mut base), dette(&mut base, &f)), (avant + 20.0, du_attendu), "{mode}");
    }
}

/// La ligne d'une facture d'achat dans la liste des pieces.
fn reste_liste(base: &mut Base, faf: &str) -> i64 {
    pieces::lire_toutes_pieces_fournisseur_sur_base(base, None, None, None, None, None, None)
        .unwrap()
        .iter()
        .find(|p| p["id"] == faf)
        .expect("la facture reste dans la liste")["reste"]
        .as_i64()
        .unwrap()
}

fn paye_sur(base: &mut Base, faf: &str) -> i64 {
    compter(base, "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM paiement_fournisseur WHERE piece_id = ?1", &parametres![faf])
}

/// Essai du 26/12/2026 : 40 000 achetes, 15 000 verses, tout annule par un
/// avoir. La liste proposait « Reste 25 000 F » et l'argent sortait.
#[test]
fn un_achat_rendu_en_entier_ne_se_paie_plus() {
    // (acompte, deja rendu) : les trois chemins qui gardent la facture.
    for (acompte, rendu) in [(Some(2_000), 0.0), (None, 3.0), (Some(2_000), 3.0)] {
        let cas = format!("acompte {acompte:?}, {rendu} deja rendus");
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let avant = sucre_en_stock(&mut base);
        let faf = acheter(&mut base, &f, 10.0, "credit", acompte); // 5 000
        if rendu > 0.0 {
            rendre_au_fournisseur(&mut base, &f, &faf, rendu);
        }
        annuler_achat(&mut base, &faf, "avoir").unwrap();
        let verse = acompte.unwrap_or(0);
        assert_eq!(statut_piece(&mut base, &faf), "emis", "{cas} : la facture est gardee");

        // Plus rien a payer, partout ou la facture se lit.
        assert_eq!(reste_liste(&mut base, &faf), 0, "{cas}");
        let papier = pieces::lire_donnees_piece_sur_base(&mut base, faf.clone()).unwrap();
        assert_eq!(papier["totaux"]["reste_du"], 0, "{cas}");
        assert!(chantiers::lire_factures_fournisseur_ouvertes_sur_base(&mut base, f.clone()).unwrap().is_empty(), "{cas}");

        // Et le serveur refuse, sans rien ecrire.
        let e = argent::regler_dette_fournisseur_sur_base(&mut base, f.clone(), 5_000 - verse, "especes".into(), None, Some(faf.clone())).unwrap_err();
        assert!(e.contains("avoir"), "{e}");
        assert_eq!((tiroir(&mut base), paye_sur(&mut base, &faf)), (-verse, verse), "{cas}");
        assert_eq!((sucre_en_stock(&mut base), dette(&mut base, &f)), (avant, 0), "{cas}");
    }
}

#[test]
fn un_reglement_global_ne_va_pas_sur_un_achat_rendu() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let rendu = acheter(&mut base, &f, 10.0, "credit", Some(2_000));
    annuler_achat(&mut base, &rendu, "avoir").unwrap();
    // 10 000 achetes ensuite : le fournisseur en deduit les 2 000 verses.
    let neuve = acheter(&mut base, &f, 20.0, "credit", None);
    assert_eq!(dette(&mut base, &f), 8_000);

    argent::regler_dette_fournisseur_sur_base(&mut base, f.clone(), 8_000, "especes".into(), None, None).unwrap();
    assert_eq!((paye_sur(&mut base, &rendu), paye_sur(&mut base, &neuve)), (2_000, 8_000), "tout va sur la facture due");
    assert_eq!((tiroir(&mut base), dette(&mut base, &f)), (-10_000, 0));
}

#[test]
fn un_achat_rendu_en_partie_se_paie_toujours() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let faf = acheter(&mut base, &f, 10.0, "credit", None);
    rendre_au_fournisseur(&mut base, &f, &faf, 3.0);
    argent::regler_dette_fournisseur_sur_base(&mut base, f.clone(), 3_500, "especes".into(), None, Some(faf.clone())).unwrap();
    assert_eq!((tiroir(&mut base), dette(&mut base, &f)), (-3_500, 0));
    // Paye et rendu couvrent la facture : elle ne demande plus rien.
    assert_eq!(reste_liste(&mut base, &faf), 0);
}

/// 80 sacs a 500 : 40 000 ; 20 rendus en avoir : 10 000. Le choix du
/// proprietaire (26/12/2026) : « la liste doit proposer 30 000 F ».
fn achat_rendu_du_quart(base: &mut Base, f: &str, acompte: Option<i64>) -> String {
    let faf = acheter(base, f, 80.0, "credit", acompte);
    rendre_au_fournisseur(base, f, &faf, 20.0);
    faf
}

fn regler(base: &mut Base, f: &str, montant: i64, faf: Option<&str>) -> Result<Value, String> {
    argent::regler_dette_fournisseur_sur_base(base, f.into(), montant, "especes".into(), None, faf.map(str::to_string))
}

/// Le reste de la facture, partout ou il se lit : la liste, le papier et
/// les factures ouvertes disent le meme.
fn reste_partout(base: &mut Base, f: &str, faf: &str) -> i64 {
    let reste = reste_liste(base, faf);
    let papier = pieces::lire_donnees_piece_sur_base(base, faf.into()).unwrap();
    assert_eq!(papier["totaux"]["reste_du"], reste, "le papier");
    let ouvertes = chantiers::lire_factures_fournisseur_ouvertes_sur_base(base, f.into()).unwrap();
    let ouverte = ouvertes.iter().find(|p| p["piece_id"] == faf).map_or(0, |p| p["reste"].as_i64().unwrap());
    assert_eq!(ouverte, reste, "les factures ouvertes");
    reste
}

fn dernier_paiement(base: &mut Base, faf: &str) -> String {
    base.lire_une(
        "SELECT id FROM paiement_fournisseur WHERE piece_id = ?1 AND annule_paiement_id IS NULL ORDER BY cree_le DESC",
        &parametres![faf],
        |r| r.get::<String>(0),
    )
    .unwrap()
    .unwrap()
}

#[test]
fn un_achat_rendu_en_partie_ne_demande_que_la_difference() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let avant = sucre_en_stock(&mut base);
    let faf = achat_rendu_du_quart(&mut base, &f, None);
    assert_eq!((reste_partout(&mut base, &f, &faf), dette(&mut base, &f)), (30_000, 30_000), "la liste dit comme la fiche");

    // Payer les 40 000 d'avant le retour : refuse, rien n'est ecrit.
    let e = regler(&mut base, &f, 40_000, Some(&faf)).unwrap_err();
    assert!(e.contains("30000 F"), "{e}");
    assert_eq!((tiroir(&mut base), paye_sur(&mut base, &faf), dette(&mut base, &f)), (0, 0, 30_000));

    regler(&mut base, &f, 30_000, Some(&faf)).unwrap();
    assert_eq!((tiroir(&mut base), dette(&mut base, &f), reste_partout(&mut base, &f, &faf)), (-30_000, 0, 0));
    assert_eq!(statut_piece(&mut base, &faf), "paye", "tout ce qui etait du est paye");
    let fiche = fournisseurs::lire_fiche_fournisseur_sur_base(&mut base, f.clone()).unwrap();
    assert_eq!(fiche["paiements"][0]["reste_apres"], 0, "la fiche : soldee apres ce paiement");
    assert_eq!(sucre_en_stock(&mut base), avant + 60.0);

    // Le paiement annule : elle redevient due, de la difference seulement.
    let p = dernier_paiement(&mut base, &faf);
    fournisseurs::annuler_paiement_fournisseur_sur_base(&mut base, p, "erreur".into(), true, None).unwrap();
    assert_eq!((tiroir(&mut base), dette(&mut base, &f), reste_partout(&mut base, &f, &faf)), (0, 30_000, 30_000));
    assert_eq!(statut_piece(&mut base, &faf), "emis");
}

#[test]
fn l_acompte_et_le_retour_se_deduisent_tous_les_deux() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let faf = achat_rendu_du_quart(&mut base, &f, Some(5_000));
    assert_eq!((reste_partout(&mut base, &f, &faf), dette(&mut base, &f)), (25_000, 25_000));
    let p = dernier_paiement(&mut base, &faf);
    let recu = creances::lire_donnees_recu_sur_base(&mut base, p, "fournisseur".into()).unwrap();
    assert_eq!(recu["reste_du"], 25_000);
}

#[test]
fn un_retour_rembourse_en_argent_ne_baisse_pas_le_reste() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let faf = acheter(&mut base, &f, 80.0, "credit", None);
    let sucre = article_unite(&mut base, "Sucre");
    let l = vec![LigneRetourFournisseur { article_id: sucre.0, unite_vente_id: sucre.1, quantite: 20.0, facteur: sucre.2, prix_achat: 500 }];
    achats::enregistrer_retour_fournisseur_sur_base(
        &mut base, f.clone(), None, l, Some(faf.clone()), Some("remboursement".into()), Some("especes".into()), None, None,
    )
    .unwrap();
    // Le fournisseur a rendu 10 000 en especes : on lui doit toujours tout.
    assert_eq!((tiroir(&mut base), dette(&mut base, &f), reste_partout(&mut base, &f, &faf)), (10_000, 40_000, 40_000));
    regler(&mut base, &f, 40_000, Some(&faf)).unwrap();
    assert_eq!((tiroir(&mut base), dette(&mut base, &f)), (-30_000, 0));
}

#[test]
fn un_reglement_global_ne_met_que_la_difference_sur_un_achat_rendu_en_partie() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let faf = achat_rendu_du_quart(&mut base, &f, None);
    let suivante = acheter(&mut base, &f, 20.0, "credit", None); // 10 000
    assert_eq!(dette(&mut base, &f), 40_000);
    regler(&mut base, &f, 40_000, None).unwrap();
    assert_eq!((paye_sur(&mut base, &faf), paye_sur(&mut base, &suivante)), (30_000, 10_000));
    assert_eq!((statut_piece(&mut base, &faf), statut_piece(&mut base, &suivante)), ("paye".into(), "paye".into()));
    assert_eq!((tiroir(&mut base), dette(&mut base, &f)), (-40_000, 0));
}

/// Le credit que la liste montre sur chaque avoir de cette facture, du
/// plus ancien au plus recent.
fn credits_des_avoirs(base: &mut Base, faf: &str) -> Vec<i64> {
    let mut avoirs: Vec<(String, i64)> = pieces::lire_toutes_pieces_fournisseur_sur_base(base, None, None, None, None, None, None)
        .unwrap()
        .iter()
        .filter(|p| p["type_piece"] == "avoir_fournisseur" && p["piece_origine_id"] == faf)
        .map(|p| (p["numero"].as_str().unwrap().to_string(), p["reste"].as_i64().unwrap()))
        .collect();
    avoirs.sort();
    avoirs.into_iter().map(|a| a.1).collect()
}

/// La facture dit deja « deduit par avoir » : la ligne de l'avoir ne
/// montre plus que ce qu'elle n'a pas pris (demande du 26/12/2026).
#[test]
fn la_ligne_de_l_avoir_ne_montre_que_le_credit_pas_encore_deduit() {
    // (acompte, sacs rendus un retour apres l'autre, reste, credits) sur 40 000.
    let cas: [(Option<i64>, &[f64], i64, &[i64]); 5] = [
        (None, &[20.0], 30_000, &[0]),
        (Some(35_000), &[20.0], 0, &[5_000]),
        (Some(25_000), &[20.0, 20.0], 0, &[0, 5_000]),
        (Some(40_000), &[20.0], 0, &[10_000]),
        (Some(15_000), &[80.0], 0, &[15_000]),
    ];
    for (acompte, retours, reste, credits) in cas {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste");
        let faf = acheter(&mut base, &f, 80.0, "credit", acompte);
        for sacs in retours {
            rendre_au_fournisseur(&mut base, &f, &faf, *sacs);
        }
        let cas = format!("acompte {acompte:?}, rendus {retours:?}");
        assert_eq!((reste_liste(&mut base, &faf), credits_des_avoirs(&mut base, &faf)), (reste, credits.to_vec()), "{cas}");
        // Les deux lignes, ensemble, font la dette : ni oubli, ni double compte.
        let signee = compter(
            &mut base,
            "SELECT CAST(COALESCE((SELECT SUM(CASE WHEN pc.type_piece = 'facture_fournisseur' THEN lp.montant_ht + lp.montant_tva
                                                   ELSE -(lp.montant_ht + lp.montant_tva) END)
                                   FROM piece_commerciale pc JOIN ligne_piece lp ON lp.piece_id = pc.id WHERE pc.tiers_id = ?1), 0)
                  - COALESCE((SELECT SUM(montant) FROM paiement_fournisseur WHERE fournisseur_id = ?1), 0) AS BIGINT)",
            &parametres![f.clone()],
        );
        assert_eq!(reste - credits.iter().sum::<i64>(), signee, "{cas}");
        assert_eq!(dette(&mut base, &f), signee.max(0), "{cas}");
    }
}

#[test]
fn payer_la_difference_ne_fait_pas_revenir_le_credit() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste");
    let faf = achat_rendu_du_quart(&mut base, &f, None);
    regler(&mut base, &f, 30_000, Some(&faf)).unwrap();
    assert_eq!((reste_liste(&mut base, &faf), credits_des_avoirs(&mut base, &faf)), (0, vec![0]));
    // Un achat paye puis annule : la facture sort des comptes, l'avoir garde tout.
    let annule = acheter(&mut base, &f, 10.0, "comptant", None);
    annuler_achat(&mut base, &annule, "avoir").unwrap();
    assert_eq!(credits_des_avoirs(&mut base, &annule), vec![5_000], "la facture annulee ne deduit rien : tout est a deduire");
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
    let partie = acheter(&mut base, &f, 10.0, "credit", None);
    base.auditer(true);
    appliquer(&mut base, &credit, &client, 2 * p).expect("appliquer");
    annuler_reglement(&mut base, &credit, "avoir", false).expect("annuler le règlement");
    echanger(&mut base, &impayee, &l, 3.0, Some("remboursement"));
    rendre(&mut base, &vente, &lf, 1.0, "remboursement");
    annuler_facture(&mut base, &fac, "remboursement");
    rendre_au_fournisseur(&mut base, &f, &faf, 3.0);
    annuler_achat(&mut base, &faf, "avoir").expect("annuler l'achat");
    dette(&mut base, &f);
    reste_liste(&mut base, &faf);
    pieces::lire_donnees_piece_sur_base(&mut base, faf.clone()).expect("le papier");
    chantiers::lire_factures_fournisseur_ouvertes_sur_base(&mut base, f.clone()).expect("ouvertes");
    rendre_au_fournisseur(&mut base, &f, &partie, 3.0);
    regler(&mut base, &f, 5_000, Some(&partie)).expect_err("plus que le reste");
    regler(&mut base, &f, 3_500, Some(&partie)).expect("la difference");
    let dossier = base.dossier().to_string();
    let recu = base.lire_une("SELECT id FROM paiement_fournisseur WHERE piece_id = ?1 AND dossier_id = ?2", &parametres![faf.clone(), dossier], |r| r.get::<String>(0)).unwrap().unwrap();
    assert_eq!(creances::lire_donnees_recu_sur_base(&mut base, recu, "fournisseur".into()).expect("reçu")["reste_du"], 0);
    argent::regler_dette_fournisseur_sur_base(&mut base, f.clone(), 500, "especes".into(), None, Some(faf)).expect_err("soldée");
    argent::regler_dette_fournisseur_sur_base(&mut base, f, 500, "especes".into(), None, None).expect("avance");
}
