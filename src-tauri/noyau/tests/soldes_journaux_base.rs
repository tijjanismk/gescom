//! D74 : une vente soldee le dit partout, et les journaux comptables
//! suivent la marchandise rendue — par le client (sa TVA) et au
//! fournisseur. Chaque scenario verifie stock, caisse et creance ou
//! dette, sur les deux moteurs.
//!
//!   cargo test -p gescom-noyau --test soldes_journaux_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test soldes_journaux_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::coeur::journaux::Ecriture;
use gescom_noyau::parametres;
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{achats, avoirs, chantiers, creances, fournisseurs, journaux_comptables, pieces, rapports, tableau_bord};
use serde_json::Value;

struct Vente {
    id: String,
    ligne: String,
    prix: i64,
}

fn texte(base: &mut Base, sql: &str, id: &str) -> String {
    base.lire_une(sql, &parametres![id], |r| r.get::<String>(0)).unwrap().unwrap()
}

/// `quantite` kg de sucre a un client nomme ; `verse` en especes (0 : credit).
fn vendre(base: &mut Base, quantite: f64, verse: i64, tva: Option<f64>, date: Option<String>) -> Vente {
    let depot = depot_defaut(base);
    let sucre = article_unite(base, "Sucre");
    let client = client_reel(base);
    let total = (sucre.3 as f64 * quantite).round() as i64;
    let l = ParamsLigneInput {
        article_id: sucre.0, unite_vente_id: sucre.1, depot_source_id: depot.clone(),
        source_approvisionnement: "stock".into(), quantite, facteur: sucre.2,
        prix_reference: sucre.3, prix_pratique: sucre.3, taux_tva: tva, a_decouvert: None,
    };
    let v = argent::creer_vente_datee_sur_base(
        base, client, depot, if verse >= total { "comptant" } else { "credit" }.into(), vec![l], None,
        (verse > 0).then_some(verse), (verse > 0).then(|| "especes".to_string()), None, date,
    )
    .expect("vente");
    let id = v["vente_id"].as_str().unwrap().to_string();
    let ligne = texte(base, "SELECT id FROM ligne_vente WHERE vente_id = ?1", &id);
    Vente { id, ligne, prix: sucre.3 }
}

fn facturer(base: &mut Base, v: &Vente) -> String {
    let client = client_reel(base);
    argent::creer_facture_depuis_vente_sur_base(base, v.id.clone(), client, "credit".into(), None).expect("facture");
    texte(base, "SELECT piece_id FROM vente WHERE id = ?1", &v.id)
}

fn rendre(base: &mut Base, v: &Vente, quantite: f64, mode: &str) -> Value {
    let riz = article_unite(base, "Riz local");
    let pris = if mode == "echange" {
        vec![ArticlePris { article_id: riz.0, unite_vente_id: riz.1, quantite: 1.0 }]
    } else {
        vec![]
    };
    retours::enregistrer_retour_groupe_sur_base(
        base, v.id.clone(), vec![ArticleRendu { ligne_vente_id: v.ligne.clone(), quantite }],
        mode.into(), Some("especes".into()), pris, Some("remboursement".into()), Some("especes".into()),
    )
    .expect("retour")
}

/// Les pieces du filtre « Impayes uniquement » (ou « En retard »).
fn impayees(base: &mut Base, en_retard: bool) -> Vec<Value> {
    pieces::lire_toutes_pieces_client_sur_base(
        base, Some("facture".into()), None, None, None, None, None, None, Some(!en_retard), Some(en_retard), None,
    )
    .unwrap()
}

fn livre(base: &mut Base) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT)
         FROM mouvement_caisse WHERE moyen = 'especes'",
        &[],
    )
}

fn sucre_en_stock(base: &mut Base) -> f64 {
    let (sucre, depot) = (article_unite(base, "Sucre"), depot_defaut(base));
    stock(base, &sucre.0, &depot)
}

fn jour() -> String {
    gescom_noyau::utils::maintenant_iso()[..10].to_string()
}

fn journal(base: &mut Base, code: Option<&str>) -> Vec<Ecriture> {
    let e = journaux_comptables::ecritures_sur(base, "2000-01-01", &jour(), code, true).unwrap();
    for x in &e {
        assert_eq!(x.lignes.iter().map(|l| l.debit - l.credit).sum::<i64>(), 0, "{} déséquilibrée", x.libelle);
        assert!(x.lignes.iter().all(|l| l.debit >= 0 && l.credit >= 0), "{} : pas de montant négatif", x.libelle);
    }
    e
}

/// Debit moins credit d'un compte.
fn solde(e: &[Ecriture], compte: &str) -> i64 {
    e.iter().flat_map(|x| x.lignes.iter()).filter(|l| l.compte == compte).map(|l| l.debit - l.credit).sum()
}

// ---------------------------------------------------------------------
//  1. Une vente soldee sort des impayes, quelle qu'en soit la cause
// ---------------------------------------------------------------------

#[test]
fn une_facture_soldee_par_un_retour_n_est_plus_impayee() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let s0 = sucre_en_stock(&mut base);
    let v = vendre(&mut base, 4.0, 0, None, None);
    let facture = facturer(&mut base, &v);

    // Un kilo revient : la facture reste due, moins un kilo.
    rendre(&mut base, &v, 1.0, "remboursement");
    let dues = impayees(&mut base, false);
    assert_eq!((dues.len(), dues[0]["reste"].as_i64()), (1, Some(3 * v.prix)));
    assert_eq!(statut_piece(&mut base, &facture), "emis");

    // Le reste revient : plus rien n'est du.
    rendre(&mut base, &v, 3.0, "remboursement");
    assert_eq!(statut_piece(&mut base, &facture), "paye");
    assert!(impayees(&mut base, false).is_empty(), "0 F de reste n'est pas un impayé");
    assert_eq!((sucre_en_stock(&mut base), livre(&mut base)), (s0, 0), "le stock est revenu, la caisse n'a pas bougé");
    assert!(creances::lire_creances_ouvertes_sur_base(&mut base, None).unwrap().is_empty());
}

#[test]
fn une_facture_restee_emise_avant_la_correction_sort_aussi_des_impayes() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 2.0, 0, None, None);
    let facture = facturer(&mut base, &v);
    rendre(&mut base, &v, 2.0, "remboursement");
    // Comme l'ancienne version la laissait, avec une echeance passee.
    base.executer(
        "UPDATE piece_commerciale SET statut = 'emis', date_echeance = '2020-01-01' WHERE id = ?1",
        &parametres![facture],
    )
    .unwrap();
    assert!(impayees(&mut base, false).is_empty());
    assert!(impayees(&mut base, true).is_empty(), "ni en retard");
    let r = tableau_bord::lire_resume_dashboard_sur(&mut base, None).unwrap();
    assert_eq!(r["nb_creances_en_retard"], 0, "ni au tableau de bord");
}

#[test]
fn une_facture_payee_avec_un_avoir_est_payee() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let v = vendre(&mut base, 2.0, 0, None, None);
    let facture = facturer(&mut base, &v);
    avoirs::accorder_avoir_client_sur_base(&mut base, client.clone(), 2 * v.prix, "geste".into(), None).unwrap();
    avoirs::appliquer_avoir_vente_sur_base(&mut base, v.id.clone(), client.clone(), v.prix).unwrap();
    assert_eq!((statut_piece(&mut base, &facture).as_str(), impayees(&mut base, false).len()), ("emis", 1), "à moitié");
    avoirs::appliquer_avoir_vente_sur_base(&mut base, v.id.clone(), client, v.prix).unwrap();
    assert_eq!((statut_piece(&mut base, &facture).as_str(), impayees(&mut base, false).len()), ("paye", 0));
    assert_eq!(livre(&mut base), 0);
}

#[test]
fn une_creance_perdue_puis_soldee_quitte_la_liste_des_pertes() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 4.0, 0, None, None);
    chantiers::marquer_irrecouvrable_sur_base(&mut base, v.id.clone(), "parti".into()).unwrap();
    rendre(&mut base, &v, 1.0, "remboursement");
    let perdues = chantiers::lire_irrecouvrable_sur_base(&mut base).unwrap();
    assert_eq!((perdues.len(), perdues[0]["montant_perdu"].as_i64()), (1, Some(3 * v.prix)), "trois kilos restent perdus");
    rendre(&mut base, &v, 3.0, "remboursement");
    assert!(chantiers::lire_irrecouvrable_sur_base(&mut base).unwrap().is_empty());
    let traces = compter(&mut base, "SELECT CAST(COUNT(*) AS BIGINT) FROM creance_irrecouvrable", &[]);
    assert_eq!(traces, 1, "la trace reste en base");
}

/// Perdue, recouvree, le reglement annule, perdue de nouveau : une perte.
#[test]
fn une_creance_perdue_deux_fois_ne_compte_qu_une_fois() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 4.0, 0, None, None);
    let total = 4 * v.prix;
    chantiers::marquer_irrecouvrable_sur_base(&mut base, v.id.clone(), "parti".into()).unwrap();
    creances::regler_creance_exceptionnel_sur_base(&mut base, v.id.clone(), total, "especes".into(), None, None).unwrap();
    assert!(chantiers::lire_irrecouvrable_sur_base(&mut base).unwrap().is_empty(), "recouvrée");
    let paiement = texte(&mut base, "SELECT id FROM paiement WHERE vente_id = ?1", &v.id);
    creances::annuler_reglement_sur_base(&mut base, paiement, "erreur".into(), true, None).expect("annuler le règlement");
    chantiers::marquer_irrecouvrable_sur_base(&mut base, v.id.clone(), "encore parti".into()).unwrap();
    let perdues = chantiers::lire_irrecouvrable_sur_base(&mut base).unwrap();
    assert_eq!((perdues.len(), perdues[0]["montant_perdu"].as_i64()), (1, Some(total)));
    assert_eq!(perdues[0]["motif"], "encore parti");
    let tout = journal(&mut base, None);
    assert_eq!((solde(&tout, "6511"), solde(&tout, "411"), solde(&tout, "571")), (total, 0, 0));
    assert_eq!(livre(&mut base), 0);
}

// ---------------------------------------------------------------------
//  2. La TVA d'un article rendu
// ---------------------------------------------------------------------

/// Le compte de TVA des journaux dit la meme chose que le rapport TVA,
/// quelle que soit la forme du retour, echange compris (D75).
#[test]
fn la_tva_des_journaux_est_celle_du_rapport_tva() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let sucre = article_unite(&mut base, "Sucre");
    let egales = |base: &mut Base, quoi: &str| -> i64 {
        let rapport = rapports::lire_rapport_tva_sur_base(base, "2000-01-01".into(), format!("{}T23:59:59", jour())).unwrap();
        let tout = journal(base, None);
        assert_eq!(-solde(&tout, "4431"), rapport["total_tva"].as_i64().unwrap(), "{quoi}");
        assert_eq!(solde(&tout, "571"), livre(base), "{quoi} : la caisse");
        -solde(&tout, "4431")
    };
    let payee = vendre(&mut base, 3.0, 3 * sucre.3, Some(0.18), None);
    let credit = vendre(&mut base, 3.0, 0, Some(0.18), None);
    let sans_tva = vendre(&mut base, 2.0, 2 * sucre.3, None, None);
    let pleine = egales(&mut base, "avant tout retour");
    assert!(pleine > 0);

    rendre(&mut base, &payee, 1.0, "echange");
    let echange = egales(&mut base, "échange");
    assert!(echange < pleine, "le riz pris n'a pas de TVA");
    rendre(&mut base, &payee, 1.0, "remboursement");
    let apres = egales(&mut base, "remboursement");
    assert!(apres < echange);
    rendre(&mut base, &payee, 1.0, "avoir_conserve");
    let garde = egales(&mut base, "avoir gardé");
    assert!(garde < apres, "le jour du retour, même si l'avoir ne sert que plus tard");
    rendre(&mut base, &credit, 3.0, "remboursement");
    let fin = egales(&mut base, "dette éteinte");
    assert!(fin < garde);
    rendre(&mut base, &sans_tva, 1.0, "remboursement");
    assert_eq!(egales(&mut base, "sans TVA"), fin, "un article sans TVA n'en rend pas");

    let vt = journal(&mut base, Some("VT"));
    assert_eq!(vt.iter().filter(|e| e.libelle.starts_with("TVA d'un article rendu")).count(), 4);
}

#[test]
fn un_retour_rembourse_laisse_le_hors_taxe_aux_ventes() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let sucre = article_unite(&mut base, "Sucre");
    let v = vendre(&mut base, 2.0, 2 * sucre.3, Some(0.18), None);
    rendre(&mut base, &v, 2.0, "remboursement");
    let tout = journal(&mut base, None);
    // Tout est revenu, tout est rendu : ni vente, ni TVA, ni client, ni caisse.
    for compte in ["701", "4431", "411", "571"] {
        assert_eq!(solde(&tout, compte), 0, "{compte}");
    }
}

/// Le fichier du comptable suit les jours, retours compris.
#[test]
fn le_journal_des_ventes_est_dans_l_ordre_des_jours() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let il_y_a = |n: i64| (chrono::Local::now() - chrono::Duration::days(n)).format("%Y-%m-%d").to_string();
    let v = vendre(&mut base, 1.0, 0, Some(0.18), Some(il_y_a(3)));
    rendre(&mut base, &v, 1.0, "remboursement");
    base.executer("UPDATE retour SET date_retour = ?1", &parametres![format!("{}T10:00:00.000", il_y_a(2))]).unwrap();
    vendre(&mut base, 1.0, 0, None, None);
    let jours: Vec<String> = journal(&mut base, Some("VT")).into_iter().map(|e| e.date).collect();
    assert_eq!(jours, vec![il_y_a(3), il_y_a(2), il_y_a(0)]);
}

/// La vente d'un mois, rendue le mois d'apres : le premier ne bouge pas.
#[test]
fn la_tva_sort_le_jour_du_retour() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let hier = (chrono::Local::now() - chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let v = vendre(&mut base, 3.0, 0, Some(0.18), Some(hier.clone()));
    let d_hier = |base: &mut Base| {
        solde(&journaux_comptables::ecritures_sur(base, &hier, &hier, None, true).unwrap(), "4431")
    };
    let avant = d_hier(&mut base);
    assert!(avant < 0);
    // Un tiers, puis un tiers : le cumul de la ligne suit d'un jour a l'autre.
    rendre(&mut base, &v, 1.0, "remboursement");
    base.executer("UPDATE retour SET date_retour = ?1", &parametres![format!("{hier}T10:00:00.000")]).unwrap();
    rendre(&mut base, &v, 2.0, "remboursement");
    let veille = d_hier(&mut base);
    let j = jour();
    let du_jour = solde(&journaux_comptables::ecritures_sur(&mut base, &j, &j, None, true).unwrap(), "4431");
    assert!(veille > avant && du_jour > 0);
    assert_eq!(veille + du_jour, 0, "tout est revenu : toute la TVA est rendue, au franc près");
}

#[test]
fn une_facture_annulee_apres_un_retour_ne_garde_pas_de_tva() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let sucre = article_unite(&mut base, "Sucre");
    let v = vendre(&mut base, 4.0, 4 * sucre.3, Some(0.18), None);
    let facture = facturer(&mut base, &v);
    rendre(&mut base, &v, 1.0, "remboursement");
    pieces::annuler_facture_par_avoir_sur_base(
        &mut base, facture, Some("remboursement".into()), Some("especes".into()), Some("erreur".into()),
    )
    .expect("annulation");
    let tout = journal(&mut base, None);
    for compte in ["701", "4431", "411", "571"] {
        assert_eq!(solde(&tout, compte), 0, "{compte}");
    }
}

// ---------------------------------------------------------------------
//  3. La marchandise rendue au fournisseur
// ---------------------------------------------------------------------

fn acheter(base: &mut Base, f: &str, quantite: f64, comptant: bool) -> String {
    let sucre = article_unite(base, "Sucre");
    let (mode, moyen) = if comptant { ("comptant", Some("especes".to_string())) } else { ("credit", None) };
    achats::enregistrer_achat_sur_base(
        base, Some(f.into()), None,
        vec![achats::LigneAchat { article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: 1.0, prix_achat: 500 }],
        Some(mode.into()), moyen, None, None, None, None,
    )
    .expect("achat")["piece_id"].as_str().unwrap().to_string()
}

fn rendre_au_fournisseur(base: &mut Base, f: &str, facture: &str, quantite: f64, mode: &str) -> Value {
    let sucre = article_unite(base, "Sucre");
    achats::enregistrer_retour_fournisseur_sur_base(
        base, f.into(), None,
        vec![achats::LigneRetourFournisseur {
            article_id: sucre.0, unite_vente_id: sucre.1, quantite, facteur: 1.0, prix_achat: 500,
        }],
        Some(facture.into()), Some(mode.into()), Some("especes".into()), None, None,
    )
    .expect("retour fournisseur")
}

fn dette(base: &mut Base, f: &str) -> i64 {
    chantiers::lire_dettes_fournisseurs_sur_base(base).unwrap()
        .iter().find(|d| d["id"] == f).and_then(|d| d["dette"].as_i64()).unwrap_or(0)
}

#[test]
fn rendre_au_fournisseur_baisse_la_dette_et_les_achats() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste Diallo");
    let s0 = sucre_en_stock(&mut base);
    let facture = acheter(&mut base, &f, 10.0, false);
    let r = rendre_au_fournisseur(&mut base, &f, &facture, 4.0, "avoir");
    let tout = journal(&mut base, None);
    assert_eq!((solde(&tout, "601"), solde(&tout, "401")), (3_000, -3_000));
    assert_eq!(dette(&mut base, &f), 3_000, "comme l'écran des dettes");
    assert_eq!((sucre_en_stock(&mut base), livre(&mut base)), (s0 + 6.0, 0));
    let ac = journal(&mut base, Some("AC"));
    let rendu = ac.iter().find(|e| e.libelle == "Rendu au fournisseur — Grossiste Diallo").expect("l'écriture du retour");
    assert_eq!(rendu.piece, r["numero"].as_str().unwrap(), "elle porte le numéro de l'avoir");
}

#[test]
fn le_fournisseur_qui_rembourse_remplit_la_caisse_du_comptable() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let f = fournisseur(&mut base, "Grossiste Diallo");
    let facture = acheter(&mut base, &f, 10.0, true);
    rendre_au_fournisseur(&mut base, &f, &facture, 4.0, "remboursement");
    let tout = journal(&mut base, None);
    assert_eq!(solde(&tout, "571"), livre(&mut base), "la caisse du comptable suit le tiroir");
    assert_eq!((solde(&tout, "601"), solde(&tout, "401")), (3_000, 0), "plus rien entre nous");
    let rg = journal(&mut base, Some("RG"));
    assert!(rg.iter().any(|e| e.libelle == "Remboursé par le fournisseur espèces — Grossiste Diallo"));
}

#[test]
fn un_achat_annule_ne_laisse_rien_dans_les_journaux() {
    for (comptant, mode) in [(false, "avoir"), (true, "remboursement")] {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let f = fournisseur(&mut base, "Grossiste Diallo");
        let s0 = sucre_en_stock(&mut base);
        let facture = acheter(&mut base, &f, 10.0, comptant);
        achats::annuler_facture_fournisseur_par_avoir_sur_base(
            &mut base, facture, Some(mode.into()), Some("especes".into()), None, None,
        )
        .expect("annulation");
        let tout = journal(&mut base, None);
        for compte in ["601", "401", "571"] {
            assert_eq!(solde(&tout, compte), 0, "{mode} : {compte}");
        }
        assert_eq!((sucre_en_stock(&mut base), livre(&mut base), dette(&mut base, &f)), (s0, 0, 0), "{mode}");
    }
}

/// Une facture saisie dans Pieces, en sacs de 50 kg : le stock compte en
/// kilos, son prix aussi.
#[test]
fn une_facture_en_sacs_se_valorise_au_kilo() {
    let mut base = base_avec_demo();
    let sucre = article_unite(&mut base, "Sucre");
    let sac = texte(&mut base, "SELECT id FROM unite_vente WHERE article_id = ?1 AND facteur > 1", &sucre.0);
    let f = fournisseur(&mut base, "Grossiste Diallo");
    let s0 = sucre_en_stock(&mut base);
    let facture = piece_fournisseur(&mut base, &f, "facture_fournisseur", &(sucre.0.clone(), sac, 50.0, 25_000), 2.0);
    valider(&mut base, &facture);
    let tout = journal(&mut base, None);
    assert_eq!((solde(&tout, "601"), solde(&tout, "401"), dette(&mut base, &f)), (50_000, -50_000, 50_000));
    let prix = compter(&mut base, "SELECT CAST(dernier_prix_achat AS BIGINT) FROM article WHERE id = ?1", &parametres![sucre.0]);
    assert_eq!(prix, 500, "le kilo, pas le sac");
    annuler_achat(&mut base, facture);
    let tout = journal(&mut base, None);
    assert_eq!((solde(&tout, "601"), solde(&tout, "401"), dette(&mut base, &f)), (0, 0, 0));
    assert_eq!(sucre_en_stock(&mut base), s0);
}

/// Commande, bon de reception, facture : c'est le bon qui fait entrer la
/// marchandise. L'achat s'ecrit quand meme, et son retour l'efface.
#[test]
fn un_achat_recu_par_un_bon_s_ecrit_et_s_annule() {
    let mut base = base_avec_demo();
    let sucre = article_unite(&mut base, "Sucre");
    let f = fournisseur(&mut base, "Grossiste Diallo");
    let s0 = sucre_en_stock(&mut base);
    let kilo = (sucre.0, sucre.1, 1.0, 500);
    let recu = |base: &mut Base| -> String {
        let bon = piece_fournisseur(base, &f, "bon_reception", &kilo, 10.0);
        pieces::changer_statut_piece_sur_base(base, bon.clone(), "emis".into()).expect("émettre");
        pieces::convertir_piece_sur_base(base, bon, "facture_fournisseur".into()).expect("facturer")["id"].as_str().unwrap().to_string()
    };
    let facture = recu(&mut base);
    assert!(journal(&mut base, Some("AC")).is_empty(), "un brouillon n'est pas un achat");
    valider(&mut base, &facture);
    let e = journal(&mut base, None);
    assert_eq!((solde(&e, "601"), solde(&e, "401"), dette(&mut base, &f)), (5_000, -5_000, 5_000));
    rendre_au_fournisseur(&mut base, &f, &facture, 4.0, "avoir");
    let e = journal(&mut base, None);
    assert_eq!((solde(&e, "601"), solde(&e, "401"), dette(&mut base, &f)), (3_000, -3_000, 3_000));

    // Un second, annule en entier : il ne reste que le premier.
    let autre = recu(&mut base);
    valider(&mut base, &autre);
    annuler_achat(&mut base, autre);
    let e = journal(&mut base, None);
    assert_eq!((solde(&e, "601"), solde(&e, "401"), dette(&mut base, &f)), (3_000, -3_000, 3_000));
    assert_eq!(sucre_en_stock(&mut base), s0 + 6.0);
}

fn piece_fournisseur(base: &mut Base, f: &str, type_piece: &str, article: &(String, String, f64, i64), quantite: f64) -> String {
    pieces::creer_piece_fournisseur_sur_base(
        base, f.into(), type_piece.into(), vec![ligne(article, quantite)], None, None, None, None, None,
    )
    .expect("pièce fournisseur")["id"].as_str().unwrap().to_string()
}

fn valider(base: &mut Base, facture: &str) {
    achats::valider_facture_fournisseur_sur_base(base, facture.into(), "credit".into(), None, None, None).expect("validation");
}

fn annuler_achat(base: &mut Base, facture: String) {
    achats::annuler_facture_fournisseur_par_avoir_sur_base(base, facture, Some("avoir".into()), None, None, None).expect("annulation");
}

/// Dix sacs empruntes au voisin et rendus : jamais un achat (D42), meme
/// quand l'article a deja un prix d'achat.
#[test]
fn une_marchandise_rendue_sans_facture_ne_s_ecrit_pas() {
    let mut base = base_avec_demo();
    let sucre = article_unite(&mut base, "Sucre");
    let f = fournisseur(&mut base, "Voisin");
    acheter(&mut base, &f, 10.0, false);
    let s0 = sucre_en_stock(&mut base);
    fournisseurs::enregistrer_retour_sans_facture_sur_base(&mut base, sucre.0, None, 2.0, Some(f), None, None).unwrap();
    assert_eq!(sucre_en_stock(&mut base), s0 - 2.0);
    let ac = journal(&mut base, Some("AC"));
    assert_eq!((ac.len(), solde(&ac, "601"), solde(&ac, "401")), (1, 5_000, -5_000), "l'achat seul");
}

#[test]
fn tout_ce_qui_change_ici_passe_le_detecteur() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let f = fournisseur(&mut base, "Grossiste Diallo");
    let v = vendre(&mut base, 3.0, 0, Some(0.18), None);
    facturer(&mut base, &v);
    let w = vendre(&mut base, 1.0, 0, None, None);
    facturer(&mut base, &w);
    avoirs::accorder_avoir_client_sur_base(&mut base, client.clone(), w.prix, "geste".into(), None).unwrap();
    let facture = acheter(&mut base, &f, 10.0, true);
    base.auditer(true);
    rendre(&mut base, &v, 3.0, "remboursement");
    avoirs::appliquer_avoir_vente_sur_base(&mut base, w.id, client, w.prix).unwrap();
    rendre_au_fournisseur(&mut base, &f, &facture, 1.0, "remboursement");
    impayees(&mut base, false);
    chantiers::lire_irrecouvrable_sur_base(&mut base).unwrap();
    rapports::lire_rapport_tva_sur_base(&mut base, "2000-01-01".into(), jour()).unwrap();
    journal(&mut base, None);
}
