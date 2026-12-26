//! Lot 10 (D71) : les defauts trouves apres la revue du 20/11/2026, en
//! suivant la journee d'une boutique. Chaque scenario joue le geste de
//! l'ecran, puis verifie stock, caisse et creance, sur les deux moteurs.
//!
//!   cargo test -p gescom-noyau --test neuf_defauts_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test neuf_defauts_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::coeur::journaux::Ecriture;
use gescom_noyau::parametres;
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{achats, amorcage, avoirs, chantiers, cheques, creances, journaux_comptables, pieces};
use serde_json::Value;

struct Vente {
    id: String,
    ligne: String,
    prix: i64,
}

/// `quantite` kg de sucre a un client nomme ; `verse` en `moyen` (0 : credit).
fn vendre(base: &mut Base, quantite: f64, verse: i64, moyen: &str) -> Vente {
    vendre_le(base, quantite, verse, moyen, None)
}

fn vendre_le(base: &mut Base, quantite: f64, verse: i64, moyen: &str, date: Option<String>) -> Vente {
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
        taux_tva: None,
        a_decouvert: None,
    };
    let mode = if verse >= total { "comptant" } else { "credit" };
    let v = argent::creer_vente_datee_sur_base(
        base, client, depot, mode.into(), vec![l], None,
        (verse > 0).then_some(verse), (verse > 0).then(|| moyen.to_string()), None, date,
    )
    .expect("vente");
    let id = v["vente_id"].as_str().unwrap().to_string();
    let ligne = texte(base, "SELECT id FROM ligne_vente WHERE vente_id = ?1", &id);
    Vente { id, ligne, prix: sucre.3 }
}

fn texte(base: &mut Base, sql: &str, id: &str) -> String {
    base.lire_une(sql, &parametres![id], |r| r.get::<String>(0)).unwrap().unwrap()
}

fn statut(base: &mut Base, vente: &str) -> String {
    texte(base, "SELECT statut FROM vente WHERE id = ?1", vente)
}

fn paye(base: &mut Base, vente: &str) -> i64 {
    compter(base, "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM paiement WHERE vente_id = ?1", &parametres![vente])
}

/// Entrees moins sorties d'un moyen dans le livre de caisse.
fn livre(base: &mut Base, moyen: &str) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT)
         FROM mouvement_caisse WHERE moyen = ?1",
        &parametres![moyen],
    )
}

fn nb_retours(base: &mut Base) -> i64 {
    compter(base, "SELECT CAST(COUNT(*) AS BIGINT) FROM retour", &[])
}

fn sucre_en_stock(base: &mut Base) -> f64 {
    let sucre = article_unite(base, "Sucre");
    let depot = depot_defaut(base);
    stock(base, &sucre.0, &depot)
}

fn rendu(v: &Vente, quantite: f64) -> Vec<ArticleRendu> {
    vec![ArticleRendu { ligne_vente_id: v.ligne.clone(), quantite }]
}

fn rembourser(base: &mut Base, cle: Option<&str>, v: &Vente, quantite: f64) -> Result<Value, String> {
    retours::enregistrer_retour_groupe_avec_cle_sur_base(
        base, cle.map(str::to_string), v.id.clone(), rendu(v, quantite),
        "remboursement".into(), Some("especes".into()), vec![], None, None,
    )
}

fn cle() -> String {
    uuid::Uuid::new_v4().to_string()
}

// ---------------------------------------------------------------------
//  1. Un retour ne rouvre pas une vente sortie des comptes
// ---------------------------------------------------------------------

#[test]
fn un_retour_partiel_laisse_la_vente_irrecouvrable() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 4.0, 0, "especes");
    chantiers::marquer_irrecouvrable_sur_base(&mut base, v.id.clone(), "parti".into()).unwrap();
    let s0 = sucre_en_stock(&mut base);

    let r = rembourser(&mut base, None, &v, 1.0).expect("la marchandise revient vraiment");
    assert_eq!((r["part_creance"].as_i64(), r["part_especes"].as_i64()), (Some(v.prix), Some(0)));
    assert_eq!(statut(&mut base, &v.id), "irrecouvrable", "le reste est toujours perdu");
    assert_eq!(sucre_en_stock(&mut base), s0 + 1.0);
    assert_eq!(livre(&mut base, "especes"), 0, "rien ne sort du tiroir");
    let ouvertes = creances::lire_creances_ouvertes_sur_base(&mut base, None).unwrap();
    assert!(ouvertes.iter().all(|c| serde_json::to_value(c).unwrap()["vente_id"] != v.id.as_str()), "pas revenue dans les créances");

    // Tout revient : il ne reste rien de perdu.
    rembourser(&mut base, None, &v, 3.0).unwrap();
    assert_eq!(statut(&mut base, &v.id), "payee");
    assert_eq!(sucre_en_stock(&mut base), s0 + 4.0);
}

#[test]
fn un_retour_sur_une_vente_annulee_est_refuse() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 2.0, 0, "especes");
    base.executer("UPDATE vente SET statut = 'annulee' WHERE id = ?1", &parametres![v.id.clone()]).unwrap();
    let (s0, c0) = (sucre_en_stock(&mut base), livre(&mut base, "especes"));
    let e = rembourser(&mut base, None, &v, 1.0).unwrap_err();
    assert!(e.contains("annulée"), "{e}");
    let e = retours::enregistrer_retour_sur_base(
        &mut base, v.id.clone(), v.ligne.clone(), 1.0, "remboursement".into(), Some("especes".into()),
        None, None, None, None, None,
    )
    .unwrap_err();
    assert!(e.contains("annulée"), "{e}");
    assert_eq!((sucre_en_stock(&mut base), livre(&mut base, "especes"), nb_retours(&mut base)), (s0, c0, 0));
    assert_eq!(statut(&mut base, &v.id), "annulee");
}

// ---------------------------------------------------------------------
//  2. Un retour renvoye ne se fait qu'une fois
// ---------------------------------------------------------------------

#[test]
fn le_meme_retour_envoye_deux_fois_ne_rend_qu_une_fois() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 4.0, 4 * prix, "especes");
    let (s0, c0) = (sucre_en_stock(&mut base), livre(&mut base, "especes"));
    let k = cle();

    let un = rembourser(&mut base, Some(&k), &v, 1.0).unwrap();
    // La reponse s'est perdue : le vendeur recommence, en majuscules ou non.
    let deux = rembourser(&mut base, Some(&k.to_uppercase()), &v, 1.0).unwrap();
    assert_eq!(deux["deja_enregistree"], true);
    for champ in ["retours", "montant_credit", "part_creance", "part_client", "part_especes", "part_avoir", "reliquat", "numero_avoir"] {
        assert_eq!(un[champ], deux[champ], "{champ}");
    }
    assert_eq!(nb_retours(&mut base), 1);
    assert_eq!(sucre_en_stock(&mut base), s0 + 1.0, "un seul sac revient");
    assert_eq!(livre(&mut base, "especes"), c0 - prix, "l'argent ne sort qu'une fois");

    // Un AUTRE retour (autre cle) passe normalement.
    rembourser(&mut base, Some(&cle()), &v, 1.0).unwrap();
    assert_eq!((nb_retours(&mut base), livre(&mut base, "especes")), (2, c0 - 2 * prix));
}

#[test]
fn un_retour_renvoye_autrement_est_refuse_et_le_dit() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 4.0, 4 * prix, "especes");
    let k = cle();
    rembourser(&mut base, Some(&k), &v, 1.0).unwrap();
    let c1 = livre(&mut base, "especes");
    let e = rembourser(&mut base, Some(&k), &v, 2.0).unwrap_err();
    assert!(e.contains("déjà enregistré"), "{e}");
    let e = retours::enregistrer_retour_groupe_avec_cle_sur_base(
        &mut base, Some(k.clone()), v.id.clone(), rendu(&v, 1.0), "avoir_conserve".into(), None, vec![], None, None,
    )
    .unwrap_err();
    assert!(e.contains("déjà enregistré"), "{e}");
    assert!(rembourser(&mut base, Some("pas-un-uuid"), &v, 1.0).unwrap_err().contains("illisible"));
    // La cle d'une AUTRE vente ne rend pas son retour ici.
    let w = vendre(&mut base, 1.0, prix, "especes");
    assert!(rembourser(&mut base, Some(&k), &w, 1.0).is_err());
    assert_eq!((nb_retours(&mut base), livre(&mut base, "especes")), (1, c1 + prix));
}

#[test]
fn un_avoir_et_un_echange_renvoyes_rendent_la_meme_reponse() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let (sucre, riz) = (article_unite(&mut base, "Sucre"), article_unite(&mut base, "Riz local"));
    let v = vendre(&mut base, 6.0, 6 * sucre.3, "especes");
    let k = cle();
    let avoir = |base: &mut Base| retours::enregistrer_retour_groupe_avec_cle_sur_base(
        base, Some(k.clone()), v.id.clone(), rendu(&v, 2.0), "avoir_conserve".into(), None, vec![], None, None,
    ).unwrap();
    let (un, deux) = (avoir(&mut base), avoir(&mut base));
    // Ce que la fenetre dit d'un avoir. (`part_especes` et `part_avoir` du
    // premier envoi disent comment la vente avait ete payee, pas ce qui
    // sort : elle ne les lit qu'en remboursement.)
    for champ in ["montant_credit", "part_creance", "part_client", "numero_avoir"] {
        assert_eq!(un[champ], deux[champ], "avoir : {champ}");
    }
    assert_eq!(compter(&mut base, "SELECT CAST(COUNT(*) AS BIGINT) FROM avoir", &[]), 1);

    // Echange : la difference se paie ou se rend une seule fois, et un
    // article pris different n'est pas le meme geste.
    let k = cle();
    let echanger = |base: &mut Base, q: f64| retours::enregistrer_retour_groupe_avec_cle_sur_base(
        base, Some(k.clone()), v.id.clone(), rendu(&v, 1.0), "echange".into(), Some("especes".into()),
        vec![ArticlePris { article_id: riz.0.clone(), unite_vente_id: riz.1.clone(), quantite: q }],
        Some("remboursement".into()), Some("especes".into()),
    );
    let c0 = livre(&mut base, "especes");
    let (un, c1) = (echanger(&mut base, 2.0).unwrap(), livre(&mut base, "especes"));
    let deux = echanger(&mut base, 2.0).unwrap();
    assert_eq!(un["reliquat"], sucre.3 - 2 * riz.3);
    assert_eq!((&un["reliquat"], &un["part_creance"]), (&deux["reliquat"], &deux["part_creance"]));
    assert_eq!(c1 - c0, 2 * riz.3 - sucre.3);
    assert_eq!(livre(&mut base, "especes"), c1);
    assert!(echanger(&mut base, 3.0).unwrap_err().contains("déjà enregistré"));
}

#[test]
fn un_avoir_entame_ne_change_pas_la_reponse_du_renvoi() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 4.0, 4 * prix, "especes");
    let k = cle();
    let garder = |base: &mut Base| retours::enregistrer_retour_groupe_avec_cle_sur_base(
        base, Some(k.clone()), v.id.clone(), rendu(&v, 2.0), "avoir_conserve".into(), None, vec![], None, None,
    ).unwrap();
    let un = garder(&mut base);
    // Une autre caisse s'en sert avant le renvoi.
    let w = vendre(&mut base, 1.0, 0, "especes");
    let client = client_reel(&mut base);
    avoirs::appliquer_avoir_vente_sur_base(&mut base, w.id.clone(), client, prix).unwrap();
    assert_eq!(garder(&mut base)["part_client"], un["part_client"]);
    assert_eq!(un["part_client"], 2 * prix);
}

// ---------------------------------------------------------------------
//  3. Un cheque pris a la vente, puis rejete
// ---------------------------------------------------------------------

/// Ce que l'ecran envoie : la vente, jamais le paiement.
fn cheque_de_l_ecran(base: &mut Base, v: &Vente, numero: &str, montant: i64) -> String {
    cheques::enregistrer_cheque_sur_base(
        base, None, Some(v.id.clone()), numero.into(), "BDM".into(), Some("Awa".into()), montant, None, None,
    )
    .unwrap()
}

fn rejeter(base: &mut Base, cheque: &str) -> Value {
    cheques::changer_statut_cheque_sur_base(base, cheque.into(), "rejete".into(), Some("sans provision".into())).unwrap()
}

#[test]
fn le_cheque_du_comptoir_rejete_rouvre_la_creance() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 2.0, 2 * prix, "cheque");
    assert_eq!((statut(&mut base, &v.id).as_str(), livre(&mut base, "cheque")), ("payee", 2 * prix));
    let ch = cheque_de_l_ecran(&mut base, &v, "77", 2 * prix);

    let r = rejeter(&mut base, &ch);
    assert_eq!(r["creance_rouverte"], true);
    assert_eq!(paye(&mut base, &v.id), 0, "le chèque ne vaut plus rien");
    assert_eq!(statut(&mut base, &v.id), "creance_ouverte");
    assert_eq!(livre(&mut base, "cheque"), 0, "le livre de caisse porte l'inverse");
}

#[test]
fn un_ancien_cheque_sans_lien_retrouve_son_paiement_au_rejet() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 2.0, 2 * prix, "cheque");
    let ch = cheque_de_l_ecran(&mut base, &v, "78", 2 * prix);
    // Comme ils s'ecrivaient avant : sans paiement.
    base.executer("UPDATE cheque_recu SET paiement_id = NULL WHERE id = ?1", &parametres![ch.clone()]).unwrap();
    assert_eq!(rejeter(&mut base, &ch)["creance_rouverte"], true);
    assert_eq!((paye(&mut base, &v.id), livre(&mut base, "cheque")), (0, 0));
}

/// L'ancien cheque dont le reglement a deja ete annule a la main ne prend
/// pas celui d'un autre cheque, venu payer la meme vente ensuite.
#[test]
fn un_ancien_cheque_ne_defait_pas_le_reglement_suivant() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 1.0, prix, "cheque");
    let ch = cheque_de_l_ecran(&mut base, &v, "80", prix);
    base.executer("UPDATE cheque_recu SET paiement_id = NULL WHERE id = ?1", &parametres![ch.clone()]).unwrap();
    let premier = texte(&mut base, "SELECT id FROM paiement WHERE vente_id = ?1", &v.id);
    creances::annuler_reglement_sur_base(&mut base, premier, "chèque impayé".into(), false, None).unwrap();
    creances::regler_creance_sur_base(&mut base, v.id.clone(), prix, "cheque".into(), None).unwrap();
    let r = rejeter(&mut base, &ch);
    assert_eq!((r["creance_rouverte"].as_bool(), r["paiement_annule"].as_bool()), (Some(false), Some(false)));
    assert_eq!((paye(&mut base, &v.id), statut(&mut base, &v.id).as_str()), (prix, "payee"), "le second chèque tient");
}

#[test]
fn deux_cheques_du_meme_montant_ne_se_prennent_pas_leur_paiement() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let v = vendre(&mut base, 2.0, prix, "cheque");
    let un = cheque_de_l_ecran(&mut base, &v, "1", prix);
    creances::regler_creance_sur_base(&mut base, v.id.clone(), prix, "cheque".into(), None).unwrap();
    let deux = cheque_de_l_ecran(&mut base, &v, "2", prix);
    rejeter(&mut base, &un);
    assert_eq!((paye(&mut base, &v.id), statut(&mut base, &v.id).as_str()), (prix, "partiellement_payee"));
    rejeter(&mut base, &deux);
    assert_eq!((paye(&mut base, &v.id), statut(&mut base, &v.id).as_str()), (0, "creance_ouverte"));
    assert_eq!(livre(&mut base, "cheque"), 0);
}

#[test]
fn un_cheque_qui_n_a_pas_paye_la_vente_n_y_touche_pas() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    // Payee en especes : aucun paiement par cheque a defaire.
    let v = vendre(&mut base, 2.0, 2 * prix, "especes");
    let comptant = client_reel(&mut base);
    argent::creer_facture_depuis_vente_sur_base(&mut base, v.id.clone(), comptant, "comptant".into(), None).unwrap();
    let ch = cheque_de_l_ecran(&mut base, &v, "9", 2 * prix);
    assert_eq!(rejeter(&mut base, &ch)["creance_rouverte"], false);
    assert_eq!((paye(&mut base, &v.id), livre(&mut base, "especes")), (2 * prix, 2 * prix));
    assert_eq!(statut(&mut base, &v.id), "payee");
    let piece = texte(&mut base, "SELECT pc.statut FROM piece_commerciale pc JOIN vente v ON v.piece_id = pc.id WHERE v.id = ?1", &v.id);
    assert_eq!(piece, "paye", "la facture d'une vente payée reste payée");
}

/// Le caissier a le droit des cheques (choix du proprietaire) : sur une
/// base neuve, et sur une base installee, une seule fois — le patron qui le
/// retire ne le voit pas revenir au demarrage suivant.
#[test]
fn le_caissier_gere_les_cheques_sauf_si_le_patron_le_retire() {
    let mut base = base_avec_demo();
    let lire = |base: &mut Base, role: &str| texte(base, "SELECT permissions FROM role WHERE nom = ?1", role);
    assert!(lire(&mut base, "caissier").contains("cheques:gerer"), "base neuve");
    if !base.peut_migrer() {
        return; // compte limite (D-6) : rien ne migre
    }
    let ancienne = r#"["ventes:creer","paiements:creer","retours:creer","clients:creer","caisse:mouvementer","pieces:creer"]"#;
    let poser = |base: &mut Base| {
        base.executer("UPDATE role SET permissions = ?1 WHERE nom = 'caissier'", &parametres![ancienne]).unwrap();
    };
    poser(&mut base);
    base.executer("DELETE FROM config_app WHERE cle = 'migration_d71_cheques_caissier'", &[]).unwrap();
    amorcage::migrations_de_donnees(&mut base);
    let apres = lire(&mut base, "caissier");
    assert!(apres.contains("cheques:gerer") && apres.contains("ventes:creer"), "base installée : {apres}");
    poser(&mut base);
    amorcage::migrations_de_donnees(&mut base);
    assert!(!lire(&mut base, "caissier").contains("cheques:gerer"), "retiré par le patron, il le reste");
}

// ---------------------------------------------------------------------
//  4. Le caissier encaisse une dette par la commande de son droit
// ---------------------------------------------------------------------

#[test]
fn encaisser_une_dette_solde_la_vente_et_sa_facture() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 2.0, 0, "especes");
    let client = client_reel(&mut base);
    argent::creer_facture_depuis_vente_sur_base(&mut base, v.id.clone(), client, "credit".into(), None).unwrap();
    argent::enregistrer_paiement_sur_base(&mut base, v.id.clone(), 2 * v.prix, "especes".into(), Some("caissier".into())).unwrap();
    assert_eq!((statut(&mut base, &v.id).as_str(), livre(&mut base, "especes")), ("payee", 2 * v.prix));
    let piece = texte(&mut base, "SELECT pc.statut FROM piece_commerciale pc JOIN vente v ON v.piece_id = pc.id WHERE v.id = ?1", &v.id);
    assert_eq!(piece, "paye");
}

// ---------------------------------------------------------------------
//  5. La facture porte le jour de la vente
// ---------------------------------------------------------------------

#[test]
fn la_facture_d_une_vente_du_cahier_porte_le_jour_de_la_vente() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let prix = article_unite(&mut base, "Sucre").3;
    let jour = (chrono::Local::now().date_naive() - chrono::Duration::days(3)).format("%Y-%m-%d").to_string();
    let aujourd_hui = chrono::Local::now().format("%Y-%m-%d").to_string();
    let v = vendre_le(&mut base, 1.0, prix, "especes", Some(jour.clone()));
    let client = client_reel(&mut base);
    argent::creer_facture_depuis_vente_sur_base(&mut base, v.id.clone(), client, "comptant".into(), None).unwrap();
    let lire = |base: &mut Base, col: &str| texte(
        base, &format!("SELECT SUBSTR(pc.{col}, 1, 10) FROM piece_commerciale pc JOIN vente v ON v.piece_id = pc.id WHERE v.id = ?1"), &v.id);
    assert_eq!(lire(&mut base, "date_piece"), jour, "le papier dit le jour de la vente");
    assert_eq!(lire(&mut base, "cree_le"), aujourd_hui, "et la base, le jour de la saisie");
}

// ---------------------------------------------------------------------
//  6. Un achat comptant paye par telephone
// ---------------------------------------------------------------------

#[test]
fn un_achat_comptant_par_orange_money_ne_vide_pas_le_tiroir() {
    let mut base = base_avec_demo();
    let f = fournisseur(&mut base, "Grossiste Diallo");
    let sucre = article_unite(&mut base, "Sucre");
    let acheter = |base: &mut Base| achats::enregistrer_achat_sur_base(
        base, Some(f.clone()), None,
        vec![achats::LigneAchat { article_id: sucre.0.clone(), unite_vente_id: sucre.1.clone(), quantite: 10.0, facteur: 1.0, prix_achat: 450 }],
        Some("comptant".into()), Some("orange_money".into()), None, None, None, None,
    );
    assert!(acheter(&mut base).is_err(), "caisse fermée : même règle que les espèces");
    ouvrir_caisse(&mut base);
    let s0 = sucre_en_stock(&mut base);
    acheter(&mut base).expect("achat");
    assert_eq!((livre(&mut base, "especes"), livre(&mut base, "orange_money")), (0, -4500));
    assert_eq!(compter(&mut base, "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM paiement_fournisseur WHERE mode = 'orange_money'", &[]), 4500);

    // Annule : le fournisseur rend par le meme chemin.
    let facture = base
        .lire_une("SELECT id FROM piece_commerciale WHERE type_piece = 'facture_fournisseur'", &[], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    achats::annuler_facture_fournisseur_par_avoir_sur_base(
        &mut base, facture, Some("remboursement".into()), Some("orange_money".into()), None, None,
    )
    .expect("annulation");
    assert_eq!((livre(&mut base, "especes"), livre(&mut base, "orange_money")), (0, 0));
    assert_eq!(sucre_en_stock(&mut base), s0);
}

// ---------------------------------------------------------------------
//  9. Les journaux comptables apres un retour
// ---------------------------------------------------------------------

fn journal(base: &mut Base, code: Option<&str>) -> Vec<Ecriture> {
    let d = gescom_noyau::utils::maintenant_iso()[..10].to_string();
    journaux_comptables::ecritures_sur(base, &d, &d, code, true).unwrap()
}

/// Debit moins credit d'un compte.
fn solde(e: &[Ecriture], compte: &str) -> i64 {
    e.iter().flat_map(|x| x.lignes.iter()).filter(|l| l.compte == compte).map(|l| l.debit - l.credit).sum()
}

#[test]
fn un_retour_a_credit_n_entre_pas_dans_la_caisse_du_comptable() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let v = vendre(&mut base, 4.0, 0, "especes");
    rembourser(&mut base, None, &v, 1.0).unwrap();
    let tout = journal(&mut base, None);
    assert_eq!(solde(&tout, "571"), 0, "aucun billet n'est entré");
    assert_eq!(solde(&tout, "411"), 3 * v.prix, "le client doit trois kilos");
    assert_eq!(solde(&tout, "701"), -3 * v.prix, "trois kilos vendus");
}

#[test]
fn chaque_forme_de_retour_laisse_la_caisse_du_comptable_egale_au_livre() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let (sucre, riz) = (article_unite(&mut base, "Sucre"), article_unite(&mut base, "Riz local"));
    let verifier = |base: &mut Base, quoi: &str| {
        let tout = journal(base, None);
        assert_eq!(solde(&tout, "571"), livre(base, "especes"), "{quoi} : espèces");
        for e in &tout {
            assert_eq!(e.lignes.iter().map(|l| l.debit - l.credit).sum::<i64>(), 0, "{quoi} : {} déséquilibrée", e.libelle);
        }
        tout
    };

    // Payee, un article rembourse.
    let v = vendre(&mut base, 4.0, 4 * sucre.3, "especes");
    rembourser(&mut base, None, &v, 1.0).unwrap();
    let e = verifier(&mut base, "remboursement");
    assert_eq!((solde(&e, "701"), solde(&e, "411")), (-3 * sucre.3, 0));

    // Echange : le client paie le complement, puis on lui rend le reliquat.
    let echanger = |base: &mut Base, q: f64| retours::enregistrer_retour_groupe_sur_base(
        base, v.id.clone(), rendu(&v, 1.0), "echange".into(), Some("especes".into()),
        vec![ArticlePris { article_id: riz.0.clone(), unite_vente_id: riz.1.clone(), quantite: q }],
        Some("remboursement".into()), Some("especes".into()),
    ).unwrap()["reliquat"].as_i64().unwrap();
    assert!(echanger(&mut base, 3.0) < 0, "le client paie");
    verifier(&mut base, "complément d'échange");
    assert!(echanger(&mut base, 0.1) > 0, "on lui rend");
    let e = verifier(&mut base, "reliquat d'échange");
    assert_eq!(solde(&e, "411"), 0, "personne ne doit rien");

    // Un avoir garde, puis rendu en especes.
    let w = vendre(&mut base, 2.0, 2 * sucre.3, "especes");
    let avant = solde(&journal(&mut base, None), "701");
    let r = retours::enregistrer_retour_groupe_sur_base(
        &mut base, w.id.clone(), rendu(&w, 1.0), "avoir_conserve".into(), None, vec![], None, None,
    ).unwrap();
    let piece = texte(&mut base, "SELECT id FROM piece_commerciale WHERE numero = ?1", r["numero_avoir"].as_str().unwrap());
    verifier(&mut base, "avoir ouvert");
    avoirs::rembourser_avoir_sur_base(&mut base, piece, sucre.3, "especes".into(), None).unwrap();
    let e = verifier(&mut base, "avoir remboursé");
    assert_eq!(solde(&e, "701"), avant + sucre.3, "compté une seule fois");
}

/// Un retour, puis la facture annulee : la vente a quitte le journal des
/// ventes, plus rien ne doit rester au client ni aux ventes.
#[test]
fn un_retour_puis_l_annulation_ne_laissent_rien_au_client() {
    for (verse, quoi) in [(4, "payée"), (0, "à crédit")] {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let prix = article_unite(&mut base, "Sucre").3;
        let v = vendre(&mut base, 4.0, verse * prix, "especes");
        let client = client_reel(&mut base);
        argent::creer_facture_depuis_vente_sur_base(&mut base, v.id.clone(), client, "comptant".into(), None).unwrap();
        rembourser(&mut base, None, &v, 1.0).unwrap();
        let piece = texte(&mut base, "SELECT piece_id FROM vente WHERE id = ?1", &v.id);
        pieces::annuler_facture_par_avoir_sur_base(
            &mut base, piece, Some("remboursement".into()), Some("especes".into()), Some("erreur".into()),
        )
        .expect("annulation");
        let e = journal(&mut base, None);
        assert_eq!((solde(&e, "411"), solde(&e, "701"), solde(&e, "571")), (0, 0, 0), "{quoi}");
        assert_eq!(livre(&mut base, "especes"), 0, "{quoi}");
    }
}

#[test]
fn un_avoir_accorde_puis_rembourse_a_son_propre_compte() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let r = avoirs::accorder_avoir_client_sur_base(&mut base, client, 2000, "geste".into(), None).unwrap();
    let piece = r["piece_id"].as_str().unwrap().to_string();
    avoirs::rembourser_avoir_sur_base(&mut base, piece, 2000, "especes".into(), None).unwrap();
    let e = journal(&mut base, None);
    assert_eq!((solde(&e, "7019"), solde(&e, "701"), solde(&e, "571")), (2000, 0, -2000));
}

#[test]
fn tout_ce_qui_change_ici_passe_le_detecteur() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let (sucre, riz) = (article_unite(&mut base, "Sucre"), article_unite(&mut base, "Riz local"));
    let v = vendre(&mut base, 4.0, sucre.3, "cheque");
    base.auditer(true);
    let k = cle();
    let echanger = |base: &mut Base| retours::enregistrer_retour_groupe_avec_cle_sur_base(
        base, Some(k.clone()), v.id.clone(), rendu(&v, 1.0), "echange".into(), Some("especes".into()),
        vec![ArticlePris { article_id: riz.0.clone(), unite_vente_id: riz.1.clone(), quantite: 1.0 }], None, None,
    ).expect("échange");
    echanger(&mut base);
    echanger(&mut base);
    let k = cle();
    for _ in 0..2 {
        rembourser(&mut base, Some(&k), &v, 1.0).expect("retour");
    }
    let ch = cheque_de_l_ecran(&mut base, &v, "5", sucre.3);
    rejeter(&mut base, &ch);
    let client = client_reel(&mut base);
    argent::creer_facture_depuis_vente_sur_base(&mut base, v.id.clone(), client, "credit".into(), None).expect("facture");
    journal(&mut base, None);
}
