//! Lot 8 de la revue du 20/11/2026 (A6, A9, A11, A12, D2, D3, H1, I2,
//! I4, I7 et la moitie serveur de E1) : un meme chiffre a une seule
//! definition, et tous les ecrans disent pareil. Chaque scenario lit le
//! chiffre par TOUS les ecrans qui le donnent, sur les deux moteurs et
//! dans les deux versions.
//!
//!   cargo test -p gescom-noyau --test chiffres_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test chiffres_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::coeur::plafonds::Plafonds;
use gescom_noyau::pieces::{self, LignePieceInput};
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{
    auth, avoirs, caisse, catalogue_csv, chantiers, comptoir, creances, depots, dossiers, fournisseurs, journal, pagination,
    parametres, plafonds, rapports, relances, suivi_stock, tableau_bord,
};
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

const DU: &str = "2000-01-01";
const AU: &str = "2099-12-31";

type Article = (String, String, f64, i64);

// ---------------------------------------------------------------------
//  Ce que la boutique constate
// ---------------------------------------------------------------------

/// Entrees moins sorties d'un moyen, dans la session ouverte.
fn livre(base: &mut Base, moyen: &str) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT)
         FROM mouvement_caisse WHERE moyen = ?1 AND motif <> 'ouverture'",
        &parametres![moyen],
    )
}

/// Vendu moins paye : ce que le client doit sur cette vente.
fn du(base: &mut Base, vente: &str) -> i64 {
    compter(
        base,
        "SELECT CAST(COALESCE((SELECT SUM(prix_pratique * quantite) FROM ligne_vente WHERE vente_id = ?1), 0)
              - COALESCE((SELECT SUM(montant) FROM paiement WHERE vente_id = ?1), 0) AS BIGINT)",
        &parametres![vente],
    )
}

fn compte(base: &mut Base, table: &str) -> i64 {
    compter(base, &format!("SELECT CAST(COUNT(*) AS BIGINT) FROM {table}"), &[])
}

/// Toutes les tables qu'une vente touche : un rejeu n'en change aucune.
fn empreinte(base: &mut Base) -> Vec<i64> {
    ["vente", "ligne_vente", "mouvement_stock", "paiement", "mouvement_caisse", "avoir", "client", "journal", "piece_commerciale", "ligne_piece"]
        .iter()
        .map(|t| compte(base, t))
        .collect()
}

fn unite_de(base: &mut Base, nom: &str, libelle: &str) -> Article {
    base.lire_une(
        "SELECT a.id, u.id, u.facteur, u.prix_reference FROM article a JOIN unite_vente u ON u.article_id = a.id
         WHERE a.nom = ?1 AND u.libelle = ?2",
        &parametres![nom, libelle],
        |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<f64>(2)?, r.get::<i64>(3)?)),
    )
    .unwrap()
    .unwrap()
}

fn prix_achat(base: &mut Base, article: &str, prix: i64) {
    base.executer("UPDATE article SET dernier_prix_achat = ?1 WHERE id = ?2", &parametres![prix, article]).unwrap();
}

// ---------------------------------------------------------------------
//  Les gestes
// ---------------------------------------------------------------------

fn ligne_vendue(a: &Article, depot: &str, quantite: f64) -> ParamsLigneInput {
    ParamsLigneInput {
        article_id: a.0.clone(),
        unite_vente_id: a.1.clone(),
        depot_source_id: depot.into(),
        source_approvisionnement: "stock".into(),
        quantite,
        facteur: a.2,
        prix_reference: a.3,
        prix_pratique: a.3,
        taux_tva: None,
        a_decouvert: None,
    }
}

/// Une vente ; `paye` : (montant, moyen) verse sur-le-champ.
fn vendre(base: &mut Base, client: &str, a: &Article, quantite: f64, paye: Option<(i64, &str)>) -> String {
    let depot = depot_defaut(base);
    let total = (a.3 as f64 * quantite).round() as i64;
    let mode = if paye.map(|p| p.0) == Some(total) { "comptant" } else { "credit" };
    let v = argent::creer_vente_sur_base(
        base, client.into(), depot.clone(), mode.into(), vec![ligne_vendue(a, &depot, quantite)], None,
        paye.map(|p| p.0), paye.map(|p| p.1.into()), None,
    )
    .expect("vente");
    v["vente_id"].as_str().unwrap().to_string()
}

fn ligne_de(base: &mut Base, vente: &str) -> String {
    base.lire_une("SELECT id FROM ligne_vente WHERE vente_id = ?1", &parametres![vente], |r| r.get::<String>(0)).unwrap().unwrap()
}

fn rendre(base: &mut Base, v: V, vente: &str, ligne: &str, quantite: f64, mode: &str) {
    let (vente, ligne, mode) = (vente.to_string(), ligne.to_string(), mode.to_string());
    match v {
        Serveur => retours::enregistrer_retour_sur_base(base, vente, ligne, quantite, mode, None, None, None, None, None, None),
        Fenetre => retours::enregistrer_retour(conn!(base), vente, ligne, quantite, mode, None, None, None, None, None, None),
    }
    .expect("retour");
}

/// Une ligne de facture : article, quantite, prix unitaire hors taxe, TVA.
fn lp(a: &Article, quantite: f64, prix_unitaire: i64, taux_tva: f64) -> LignePieceInput {
    LignePieceInput { quantite, prix_unitaire, taux_tva, ..ligne(a, 1.0) }
}

fn facture(base: &mut Base, client: &str, lignes: Vec<LignePieceInput>, remise: f64) -> String {
    pieces::creer_piece_sur_base(base, client.into(), "facture".into(), lignes, Some(remise), None, None, None, None, None)
        .expect("facture")["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Valide la facture. Rend (vente, ce que la validation annonce).
fn valider(base: &mut Base, v: V, piece: &str, mode: &str) -> (String, Value) {
    let moyen = (mode == "comptant").then(|| "especes".to_string());
    let r = match v {
        Serveur => argent::valider_facture_sur_base(base, piece.into(), mode.into(), moyen, None, None),
        Fenetre => argent::valider_facture_sur(conn!(base), piece.into(), mode.into(), moyen, None, None),
    }
    .expect("valider");
    (r["vente_id"].as_str().unwrap().to_string(), r)
}

fn papier(base: &mut Base, v: V, piece: &str) -> Value {
    match v {
        Serveur => pieces::lire_donnees_piece_sur_base(base, piece.into()),
        Fenetre => pieces::lire_donnees_piece(conn!(base), piece.into()),
    }
    .expect("papier")
}

/// La ligne de cette piece dans la liste de l'ecran Pieces.
fn dans_la_liste(base: &mut Base, v: V, piece: &str) -> Value {
    match v {
        Serveur => pieces::lire_toutes_pieces_client_sur_base(base, None, None, None, None, None, None, None, None, None, None),
        Fenetre => pieces::lire_toutes_pieces_client(conn!(base), None, None, None, None, None, None, None, None, None, None),
    }
    .expect("liste")
    .into_iter()
    .find(|p| p["id"] == piece)
    .expect("la pièce est dans la liste")
}

// =====================================================================
//  E1 — une vente porte la cle tiree par l'ecran
// =====================================================================

#[allow(clippy::too_many_arguments)]
fn vendre_avec_cle(
    base: &mut Base, v: V, cle: Option<&str>, client: &str, mode: &str, quantite: f64, paye: Option<i64>, avoir: Option<i64>,
) -> Result<Value, String> {
    let depot = depot_defaut(base);
    let sucre = article_unite(base, "Sucre");
    let l = vec![ligne_vendue(&sucre, &depot, quantite)];
    let moyen = paye.map(|_| "especes".to_string());
    let cle = cle.map(str::to_string);
    match v {
        Serveur => argent::creer_vente_avec_cle_sur_base(base, cle, client.into(), depot, mode.into(), l, None, paye, moyen, avoir, None),
        Fenetre => argent::creer_vente_avec_cle_sur(conn!(base), cle, client.into(), depot, mode.into(), l, None, paye, moyen, avoir, None),
    }
}

/// La reponse d'un rejeu, sans la mention qui le distingue.
fn sans_mention(mut r: Value) -> Value {
    assert_eq!(r["deja_enregistree"], true, "{r}");
    r.as_object_mut().unwrap().remove("deja_enregistree");
    r
}

#[test]
fn une_vente_rejouee_avec_sa_cle_ne_s_ecrit_pas_deux_fois() {
    for v in versions() {
        let mut base = base_avec_demo();
        let caisse_ouverte = ouvrir_caisse(&mut base);
        let (client, comptant) = (client_reel(&mut base), client_generique(&mut base));
        let p = article_unite(&mut base, "Sucre").3;
        avoirs::accorder_avoir_client_sur_base(&mut base, client.clone(), 5 * p, "geste".into(), None).unwrap();
        // Au « Comptant » (sa fiche de passage), a credit avec acompte, par
        // avoir seul, a credit sans rien verser, a 5 F pres (D41).
        let cas: [(&str, &str, f64, Option<i64>, Option<i64>); 5] = [
            (&comptant, "comptant", 2.0, Some(2 * p), None),
            (&client, "credit", 3.0, Some(p), None),
            (&client, "comptant", 2.0, None, Some(2 * p)),
            (&client, "credit", 1.0, None, None),
            (&client, "comptant", 1.0, Some(p - 4), None),
        ];
        let mut premieres = Vec::new();
        for (client, mode, q, paye, avoir) in cas {
            let cle = uuid::Uuid::new_v4().to_string();
            let r = vendre_avec_cle(&mut base, v, Some(&cle), client, mode, q, paye, avoir).expect("vente");
            assert_eq!(r["vente_id"], cle, "{v:?} : la clé est l'identifiant de la vente");
            assert!(r.get("deja_enregistree").is_none(), "{v:?} : {r}");
            premieres.push((cle, r));
        }
        assert!(premieres[0].1["client_code"].as_str().unwrap().contains("PAS-"), "{v:?}");
        let avant = empreinte(&mut base);
        // La caisse s'est fermee entre-temps : un rejeu n'est pas un refus.
        caisse::fermer_session_caisse_sur(&mut base, caisse_ouverte, 0).unwrap();
        for ((client, mode, q, paye, avoir), (cle, premiere)) in cas.into_iter().zip(&premieres) {
            let r = vendre_avec_cle(&mut base, v, Some(cle), client, mode, q, paye, avoir).expect("rejeu");
            assert_eq!(&sans_mention(r), premiere, "{v:?} : même réponse");
        }
        assert_eq!(empreinte(&mut base), avant, "{v:?} : rien ne s'est écrit");
    }
}

#[test]
fn le_rejeu_rend_la_premiere_reponse_meme_apres_un_reglement() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let p = article_unite(&mut base, "Sucre").3;
        let cle = uuid::Uuid::new_v4().to_string();
        let premiere = vendre_avec_cle(&mut base, v, Some(&cle), &client, "credit", 3.0, Some(p), None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        creances::regler_creance_sur_base(&mut base, cle.clone(), 2 * p, "especes".into(), None).unwrap();
        let r = vendre_avec_cle(&mut base, v, Some(&cle), &client, "credit", 3.0, Some(p), None).unwrap();
        assert_eq!(sans_mention(r), premiere, "{v:?}");
    }
}

#[test]
fn sans_cle_ou_avec_une_autre_cle_la_vente_s_ecrit() {
    for v in versions() {
        let mut base = base_avec_demo();
        let client = client_reel(&mut base);
        for cle in [None, Some(""), Some("9f0c3a5e-8f5d-4b53-9d0e-2a6f0b7c1d11"), Some("9f0c3a5e-8f5d-4b53-9d0e-2a6f0b7c1d12")] {
            vendre_avec_cle(&mut base, v, cle, &client, "credit", 1.0, None, None).expect("vente");
        }
        assert_eq!(compte(&mut base, "vente"), 4, "{v:?}");
        // Ce qui n'est pas un uuid n'est pas une cle : rien ne s'ecrit.
        assert!(vendre_avec_cle(&mut base, v, Some("vente-1"), &client, "credit", 1.0, None, None).is_err(), "{v:?}");
        assert_eq!(compte(&mut base, "vente"), 4, "{v:?}");
    }
}

#[test]
fn la_cle_d_un_autre_dossier_ne_montre_pas_sa_vente() {
    let mut base = base_avec_demo();
    let client = client_reel(&mut base);
    let a = base.dossier().to_string();
    let cle = uuid::Uuid::new_v4().to_string();
    vendre_avec_cle(&mut base, Serveur, Some(&cle), &client, "credit", 1.0, None, None).unwrap();
    let b = dossiers::creer_dossier_sur(&mut base, "B".into(), "Boutique B".into(), None, None).unwrap()["id"].as_str().unwrap().to_string();
    base.choisir_dossier(&b).unwrap();
    let ibrahim = comptoir::creer_client_rapide_sur(&mut base, "Ibrahim".into(), None).unwrap()["id"].as_str().unwrap().to_string();
    let e = vendre_avec_cle(&mut base, Serveur, Some(&cle), &ibrahim, "credit", 1.0, None, None).unwrap_err();
    assert!(!e.contains(&client), "{e}");
    base.choisir_dossier(&a).unwrap();
    assert_eq!(compte(&mut base, "vente"), 1);
}

/// Le meme envoi deux fois en meme temps : PostgreSQL seulement, deux
/// connexions. Une seule vente, deux fois la meme reponse.
#[test]
fn deux_envois_simultanes_font_une_seule_vente() {
    let Ok(url) = std::env::var("GESCOM_PG") else { return };
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let comptant = client_generique(&mut base);
    let p = article_unite(&mut base, "Sucre").3;
    for _ in 0..5 {
        let cle = uuid::Uuid::new_v4().to_string();
        let envois: Vec<_> = (0..2)
            .map(|_| {
                let (url, cle, comptant) = (url.clone(), cle.clone(), comptant.clone());
                std::thread::spawn(move || {
                    let mut b = Base::ouvrir(&url).unwrap();
                    let vente = vendre_avec_cle(&mut b, Serveur, Some(&cle), &comptant, "comptant", 1.0, Some(p), None).expect("vente");
                    let f = argent::creer_facture_depuis_vente_sur_base(&mut b, cle, comptant, "comptant".into(), None).expect("facture");
                    (vente["client_code"].clone(), f["numero"].clone())
                })
            })
            .collect();
        let r: Vec<_> = envois.into_iter().map(|e| e.join().unwrap()).collect();
        assert_eq!(r[0], r[1]);
    }
    assert_eq!((compte(&mut base, "vente"), compte(&mut base, "piece_commerciale"), compte(&mut base, "paiement")), (5, 5, 5));
}

// =====================================================================
//  A12 — une vente du comptoir, une facture
// =====================================================================

fn facturer(base: &mut Base, v: V, vente: &str, client: &str) -> Result<Value, String> {
    match v {
        Serveur => argent::creer_facture_depuis_vente_sur_base(base, vente.into(), client.into(), "comptant".into(), None),
        Fenetre => argent::creer_facture_depuis_vente_sur(conn!(base), vente.into(), client.into(), "comptant".into(), None),
    }
}

fn compteur_factures(base: &mut Base) -> i64 {
    compter(base, "SELECT CAST(COALESCE(SUM(dernier), 0) AS BIGINT) FROM compteur_piece WHERE cle LIKE '%FAC%'", &[])
}

#[test]
fn une_vente_n_a_qu_une_facture_meme_demandee_deux_fois() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let vente = vendre(&mut base, &client, &sucre, 2.0, Some((2 * sucre.3, "especes")));
        let f1 = facturer(&mut base, v, &vente, &client).unwrap();
        let (avant, numeros) = (empreinte(&mut base), compteur_factures(&mut base));
        assert!(numeros > 0);
        let f2 = facturer(&mut base, v, &vente, &client).unwrap();
        for cle in ["piece_id", "numero", "statut"] {
            assert_eq!(f1[cle], f2[cle], "{v:?} : {cle}");
        }
        assert_eq!((empreinte(&mut base), compteur_factures(&mut base)), (avant, numeros), "{v:?}");
        // Celle d'une facture validee : la sienne, pas une seconde.
        let piece = facture(&mut base, &client, vec![lp(&sucre, 1.0, 800, 0.0)], 0.0);
        let (vente, _) = valider(&mut base, v, &piece, "credit");
        assert_eq!(facturer(&mut base, v, &vente, &client).unwrap()["piece_id"], piece, "{v:?}");
    }
}

#[test]
fn une_facture_qui_echoue_en_route_ne_laisse_rien() {
    // Le compte limite ne peut pas poser la panne.
    if std::env::var("GESCOM_PG_LIMITE").is_ok() {
        return;
    }
    for v in versions() {
        let mut base = base_avec_demo();
        let client = client_reel(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let vente = vendre(&mut base, &client, &sucre, 2.0, None);
        let (panne, reparation) = if std::env::var("GESCOM_PG").is_ok() {
            ("ALTER TABLE ligne_piece ADD CONSTRAINT panne CHECK (quantite < 0)", "ALTER TABLE ligne_piece DROP CONSTRAINT panne")
        } else {
            ("CREATE TRIGGER panne BEFORE INSERT ON ligne_piece BEGIN SELECT RAISE(ABORT, 'panne'); END", "DROP TRIGGER panne")
        };
        base.executer_lot(panne).unwrap();
        let (avant, numeros) = (empreinte(&mut base), compteur_factures(&mut base));
        assert!(facturer(&mut base, v, &vente, &client).is_err(), "{v:?}");
        assert_eq!((empreinte(&mut base), compteur_factures(&mut base)), (avant, numeros), "{v:?} : ni pièce, ni numéro perdu");
        base.executer_lot(reparation).unwrap();
        let f = facturer(&mut base, v, &vente, &client).expect("le second essai passe");
        assert_eq!(pieces::lire_lignes_piece_sur_base(&mut base, f["piece_id"].as_str().unwrap().into()).unwrap().len(), 1, "{v:?}");
    }
}

// =====================================================================
//  A9, I2, H1 — le total d'une piece
// =====================================================================

/// Le total d'une facture par tous ceux qui le donnent : le papier, la
/// liste, la validation, la creance. Rend ce total.
fn total_partout(base: &mut Base, v: V, client: &str, lignes: Vec<LignePieceInput>, remise: f64) -> i64 {
    let piece = facture(base, client, lignes, remise);
    let brouillon = papier(base, v, &piece)["totaux"].clone();
    let ttc = brouillon["total_ttc"].as_i64().unwrap();
    let additionne = brouillon["total_net"].as_i64().unwrap() + brouillon["total_tva"].as_i64().unwrap();
    assert_eq!(ttc, additionne, "{v:?} : HT net + TVA = total, sur le papier");
    let ht_moins_remise = brouillon["total_ht"].as_i64().unwrap() - brouillon["remise_montant"].as_i64().unwrap();
    assert_eq!(brouillon["total_net"], ht_moins_remise, "{v:?}");

    let (vente, r) = valider(base, v, &piece, "credit");
    assert_eq!(r["total_net"], ttc, "{v:?} : la validation annonce le papier");
    assert_eq!(du(base, &vente), ttc, "{v:?} : le client doit ce que dit le papier");
    let emis = papier(base, v, &piece);
    for cle in ["total_ht", "remise_montant", "total_net", "total_tva", "total_ttc"] {
        assert_eq!(emis["totaux"][cle], brouillon[cle], "{v:?} : {cle} ne bouge pas à la validation");
    }
    assert_eq!(emis["totaux"]["reste_du"], ttc, "{v:?}");
    let liste = dans_la_liste(base, v, &piece);
    for cle in ["total_ht", "remise_montant", "total_net", "total_tva", "total_ttc"] {
        assert_eq!(liste[cle], brouillon[cle], "{v:?} : {cle}, liste et papier");
    }
    assert_eq!(liste["reste"], ttc, "{v:?}");
    let creance = creances::lire_creances_ouvertes_sur_base(base, None).unwrap().into_iter().find(|c| c["vente_id"] == vente).unwrap();
    assert_eq!(creance["reste"], ttc, "{v:?} : l'état des créances");

    // Le recapitulatif de TVA (H1) tombe sur les totaux.
    let recap = emis["totaux"]["par_taux"].as_array().expect("par_taux").clone();
    let somme = |cle: &str| recap.iter().map(|t| t[cle].as_i64().unwrap()).sum::<i64>();
    assert_eq!((somme("montant_ht"), somme("montant_tva")), (brouillon["total_net"].as_i64().unwrap(), brouillon["total_tva"].as_i64().unwrap()), "{v:?} : {recap:?}");
    ttc
}

#[test]
fn deux_mille_vis_a_moins_trois_pour_cent() {
    for v in versions() {
        let mut base = base_avec_demo();
        let client = client_reel(&mut base);
        let vis = article_unite(&mut base, "Savon de Marseille");
        assert_eq!(total_partout(&mut base, v, &client, vec![lp(&vis, 2000.0, 15, 0.0)], 3.0), 29_100, "{v:?}");
        // La remise de la ligne fait pareil, la TVA aussi.
        let remisee = LignePieceInput { remise_pct: 3.0, ..lp(&vis, 2000.0, 15, 0.0) };
        assert_eq!(total_partout(&mut base, v, &client, vec![remisee], 0.0), 29_100, "{v:?}");
        assert_eq!(total_partout(&mut base, v, &client, vec![lp(&vis, 7.0, 15, 0.18)], 0.0), 124, "{v:?} : 105 + 19");
        // Au poids : 1,5 kg a 675 F.
        assert_eq!(total_partout(&mut base, v, &client, vec![lp(&vis, 1.5, 675, 0.0)], 0.0), 1_013, "{v:?}");
        let melange = vec![lp(&vis, 0.333, 1_250, 0.18), lp(&vis, 12.75, 333, 0.05), lp(&vis, 3.0, 1_000, 0.0)];
        total_partout(&mut base, v, &client, melange, 7.5);
    }
}

#[test]
fn la_facture_au_centime_pres_sort_son_stock_une_fois_et_se_rend_en_entier() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let depot = depot_defaut(&mut base);
        let vis = article_unite(&mut base, "Savon de Marseille");
        let avant = stock(&mut base, &vis.0, &depot);
        let piece = facture(&mut base, &client, vec![lp(&vis, 2000.0, 15, 0.18)], 3.0);
        let (vente, r) = valider(&mut base, v, &piece, "comptant");
        // 30 000 - 900 = 29 100 HT, TVA 5 238.
        assert_eq!((r["total_net"].as_i64(), livre(&mut base, "especes")), (Some(34_338), 34_338), "{v:?} : encaissé");
        assert_eq!((stock(&mut base, &vis.0, &depot), compter(&mut base, "SELECT COUNT(*) FROM mouvement_stock WHERE operation_id = ?1", &parametres![vente.clone()])),
            (avant - 2000.0, 1), "{v:?}");
        assert_eq!(compter(&mut base, "SELECT CAST(SUM(montant_tva) AS BIGINT) FROM ligne_vente WHERE vente_id = ?1", &parametres![vente.clone()]), 5_238, "{v:?}");
        assert_eq!(dans_la_liste(&mut base, v, &piece)["reste"], 0, "{v:?}");

        // Tout revient : tout est rendu, au franc.
        let lignes: Vec<(String, f64)> = base
            .lire_plusieurs("SELECT id, quantite FROM ligne_vente WHERE vente_id = ?1", &parametres![vente.clone()], |r| Ok((r.get::<String>(0)?, r.get::<f64>(1)?)))
            .unwrap();
        assert_eq!(lignes.iter().map(|l| l.1).sum::<f64>(), 2000.0, "{v:?}");
        for (l, q) in lignes {
            rendre(&mut base, v, &vente, &l, q, "remboursement");
        }
        assert_eq!((livre(&mut base, "especes"), stock(&mut base, &vis.0, &depot)), (0, avant), "{v:?}");
    }
}

#[test]
fn la_remise_globale_baisse_aussi_la_tva_partout() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let ciment = article_unite(&mut base, "Sucre");
        assert_eq!(total_partout(&mut base, v, &client, vec![lp(&ciment, 100.0, 1_000, 0.18)], 10.0), 106_200, "{v:?}");
        // Payee : la liste ne reclame plus rien.
        let piece = facture(&mut base, &client, vec![lp(&ciment, 100.0, 1_000, 0.18)], 10.0);
        valider(&mut base, v, &piece, "comptant");
        let l = dans_la_liste(&mut base, v, &piece);
        assert_eq!((l["total_tva"].as_i64(), l["total_ttc"].as_i64(), l["reste"].as_i64()), (Some(16_200), Some(106_200), Some(0)), "{v:?}");
        // Deux taux et une remise : le recapitulatif tombe juste.
        let deux = vec![lp(&ciment, 3.0, 1_111, 0.18), lp(&ciment, 7.0, 333, 0.05), lp(&ciment, 1.0, 50, 0.18), lp(&ciment, 2.0, 77, 0.0)];
        total_partout(&mut base, v, &client, deux, 7.0);
    }
}

#[test]
fn la_liste_et_le_papier_d_une_piece_fournisseur_disent_pareil() {
    for v in versions() {
        let mut base = base_avec_demo();
        let f = fournisseur(&mut base, "Grossiste");
        let sucre = article_unite(&mut base, "Sucre");
        let bon = pieces::creer_piece_fournisseur_sur_base(
            &mut base, f, "bon_commande_fournisseur".into(), vec![lp(&sucre, 100.0, 1_000, 0.18)], Some(10.0), None, None, None, None,
        )
        .unwrap()["id"].as_str().unwrap().to_string();
        let t = papier(&mut base, v, &bon)["totaux"].clone();
        let liste = match v {
            Serveur => pieces::lire_toutes_pieces_fournisseur_sur_base(&mut base, None, None, None, None, None, None),
            Fenetre => pieces::lire_toutes_pieces_fournisseur(conn!(base), None, None, None, None, None, None),
        }
        .unwrap();
        let l = liste.iter().find(|p| p["id"] == bon).unwrap();
        assert_eq!(t["total_ttc"], 106_200, "{v:?}");
        for cle in ["total_ht", "remise_montant", "total_net", "total_tva", "total_ttc"] {
            assert_eq!(l[cle], t[cle], "{v:?} : {cle}");
        }
    }
}

/// Des centaines de factures au poids, de deux a cinq lignes : ce que la
/// base additionne vaut le total annonce, au franc, dans l'ordre et avec
/// l'arrondi de CE moteur (SQLite tronque, PostgreSQL arrondit).
#[test]
fn trois_cents_factures_au_poids_tombent_juste() {
    let mut base = base_avec_demo();
    let client = client_reel(&mut base);
    let riz = article_unite(&mut base, "Riz local");
    // Un tirage qui se rejoue : toujours les memes factures.
    let mut graine: u64 = 20_261_225;
    let mut tirer = |max: u64| {
        graine = graine.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (graine >> 33) % max
    };
    for n in 0..300 {
        let lignes: Vec<LignePieceInput> = (0..2 + tirer(4))
            .map(|_| {
                let decimales = [1.0, 10.0, 1_000.0, 10_000_000.0][tirer(4) as usize];
                let quantite = (1 + tirer(30 * decimales as u64)) as f64 / decimales;
                LignePieceInput {
                    remise_pct: [0.0, 0.0, 3.0, 7.5][tirer(4) as usize],
                    ..lp(&riz, quantite, 1 + tirer(20_000) as i64, [0.0, 0.18, 0.05][tirer(3) as usize])
                }
            })
            .collect();
        let piece = facture(&mut base, &client, lignes, [0.0, 3.0, 12.5][tirer(3) as usize]);
        let annonce = papier(&mut base, Serveur, &piece)["totaux"]["total_ttc"].as_i64().unwrap();
        let (vente, r) = valider(&mut base, Serveur, &piece, "credit");
        assert_eq!((r["total_net"].as_i64(), du(&mut base, &vente)), (Some(annonce), annonce), "facture {n}");
    }
}

/// Une facture d'avant ce lot, au prix unitaire arrondi : son papier et
/// son reste ne changent pas quand on la reimprime.
#[test]
fn une_facture_d_avant_garde_son_total() {
    for v in versions() {
        let mut base = base_avec_demo();
        let client = client_reel(&mut base);
        let vis = article_unite(&mut base, "Savon de Marseille");
        let piece = facture(&mut base, &client, vec![lp(&vis, 2000.0, 15, 0.18)], 3.0);
        let (vente, _) = valider(&mut base, v, &piece, "credit");
        // Comme l'ancienne validation l'ecrivait : une ligne, 17 F l'unite.
        let premiere = ligne_de(&mut base, &vente);
        base.executer("DELETE FROM ligne_vente WHERE vente_id = ?1 AND id <> ?2", &parametres![vente.clone(), premiere]).unwrap();
        base.executer("UPDATE ligne_vente SET quantite = 2000, prix_pratique = 17, montant_tva = 5238 WHERE vente_id = ?1", &parametres![vente.clone()]).unwrap();
        assert_eq!(du(&mut base, &vente), 34_000);
        let (t, l) = (papier(&mut base, v, &piece)["totaux"].clone(), dans_la_liste(&mut base, v, &piece));
        assert_eq!((t["total_ttc"].as_i64(), t["reste_du"].as_i64()), (Some(34_000), Some(34_000)), "{v:?}");
        assert_eq!((l["total_ttc"].as_i64(), l["reste"].as_i64()), (Some(34_000), Some(34_000)), "{v:?}");

        // Sans TVA, elle disait deja 29 100 en total et 30 000 en reste : la
        // reimprimer ne la change pas (ce qu'elle devrait dire est une
        // question au proprietaire, D67).
        let piece = facture(&mut base, &client, vec![lp(&vis, 2000.0, 15, 0.0)], 3.0);
        let (vente, _) = valider(&mut base, v, &piece, "credit");
        let premiere = ligne_de(&mut base, &vente);
        base.executer("DELETE FROM ligne_vente WHERE vente_id = ?1 AND id <> ?2", &parametres![vente.clone(), premiere]).unwrap();
        base.executer("UPDATE ligne_vente SET quantite = 2000, prix_pratique = 15 WHERE vente_id = ?1", &parametres![vente]).unwrap();
        let t = papier(&mut base, v, &piece)["totaux"].clone();
        assert_eq!((t["total_net"].as_i64(), t["reste_du"].as_i64()), (Some(29_100), Some(30_000)), "{v:?}");
        assert_eq!(dans_la_liste(&mut base, v, &piece)["reste"], 30_000, "{v:?} : la liste dit la créance");
    }
}

// =====================================================================
//  D2 — la caisse : les billets, et le reste
// =====================================================================

#[test]
fn la_tuile_caisse_separe_les_billets_du_mobile_money() {
    for v in versions() {
        let mut base = base_avec_demo();
        caisse::ouvrir_session_caisse_sur(&mut base, 10_000, "patron".into()).unwrap();
        let client = client_reel(&mut base);
        let savon = article_unite(&mut base, "Sucre");
        vendre(&mut base, &client, &(savon.0.clone(), savon.1.clone(), 1.0, 800), 25.0, Some((20_000, "especes")));
        vendre(&mut base, &client, &(savon.0.clone(), savon.1.clone(), 1.0, 800), 65.0, Some((52_000, "orange_money")));
        caisse::enregistrer_depense_sur_base(&mut base, 2_000, "Transport".into(), None, Some("orange_money".into()), None).unwrap();
        let (bord, ecran) = match v {
            Serveur => (tableau_bord::lire_resume_dashboard_sur(&mut base, None).unwrap(), caisse::lire_resume_caisse_sur(&mut base).unwrap()),
            Fenetre => (tableau_bord::lire_resume_dashboard(conn!(base), None).unwrap(), caisse::lire_resume_caisse(conn!(base)).unwrap()),
        };
        assert_eq!((bord["caisse_solde"].as_i64(), bord["caisse_hors_tiroir"].as_i64()), (Some(30_000), Some(50_000)), "{v:?}");
        assert_eq!((&bord["caisse_solde"], &bord["caisse_hors_tiroir"]), (&ecran["solde_theorique"], &ecran["hors_tiroir"]), "{v:?} : l'écran Caisse");
    }
}

// =====================================================================
//  I7 — la valeur du stock
// =====================================================================

/// La valeur du stock et le nombre d'articles en negatif, par les trois
/// ecrans qui les donnent.
fn valeur_du_stock(base: &mut Base, v: V) -> (i64, i64) {
    let (magasins, rapport, etat) = match v {
        Serveur => (
            depots::lire_depots_detail_sur_base(base).unwrap(),
            rapports::lire_rapport_stock_sur_base(base).unwrap(),
            catalogue_csv::lire_etat_stock_sur_base(base, None, None).unwrap(),
        ),
        Fenetre => (
            depots::lire_depots_detail(conn!(base)).unwrap(),
            rapports::lire_rapport_stock(conn!(base)).unwrap(),
            catalogue_csv::lire_etat_stock(conn!(base), None, None).unwrap(),
        ),
    };
    // Un magasin ferme garde sa valeur sur sa ligne ; elle n'entre dans
    // aucun total.
    let magasins: Vec<Value> = magasins.into_iter().filter(|m| m["actif"] == true).collect();
    let somme = |l: &[Value], cle: &str| l.iter().map(|x| x[cle].as_i64().unwrap()).sum::<i64>();
    let valeurs = (somme(&magasins, "valeur_stock"), somme(&rapport, "valeur_stock"), etat["valeur_totale"].as_i64().unwrap());
    assert_eq!(valeurs, (valeurs.0, valeurs.0, valeurs.0), "{v:?} : magasins, rapport, état du stock");
    let negatifs = (
        somme(&magasins, "nb_negatifs"),
        rapport.iter().filter(|l| l["en_negatif"] == true).count() as i64,
        etat["nb_negatifs"].as_i64().unwrap(),
    );
    assert_eq!(negatifs, (negatifs.0, negatifs.0, negatifs.0), "{v:?} : les articles en négatif");
    assert!(rapport.iter().all(|l| l["valeur_stock"].as_i64().unwrap() >= 0), "{v:?}");
    (valeurs.0, negatifs.0)
}

#[test]
fn un_stock_negatif_vaut_zero_et_se_signale_partout() {
    for v in versions() {
        let mut base = base_avec_demo();
        base.executer("UPDATE article SET dernier_prix_achat = NULL", &[]).unwrap();
        let client = client_reel(&mut base);
        let (sucre, riz) = (article_unite(&mut base, "Sucre"), article_unite(&mut base, "Riz local"));
        prix_achat(&mut base, &sucre.0, 500);
        prix_achat(&mut base, &riz.0, 400);
        assert_eq!(valeur_du_stock(&mut base, v), (200 * 500 + 150 * 400, 0), "{v:?}");

        // 100 kg de riz de trop : le riz vaut 0, pas -40 000.
        vendre(&mut base, &client, &riz, 250.0, None);
        assert_eq!(valeur_du_stock(&mut base, v), (100_000, 1), "{v:?}");

        // Le riz de l'annexe garde sa valeur : le manque est au magasin.
        let annexe = depots::creer_depot_sur_base(&mut base, "Annexe".into(), None).unwrap()["id"].as_str().unwrap().to_string();
        let dossier = base.dossier().to_string();
        let mut poser = |article: &str, delta: f64| {
            base.executer(
                "INSERT INTO mouvement_stock (id, article_id, depot_id, type_mouvement, quantite_delta, date_mouvement, cree_le, origine, dossier_id)
                 VALUES (?1, ?2, ?3, 'entree', ?4, '2026-12-25', '2026-12-25', 'test', ?5)",
                &parametres![uuid::Uuid::new_v4().to_string(), article, annexe.clone(), delta, dossier.clone()],
            )
            .unwrap();
        };
        poser(&riz.0, 10.5);
        assert_eq!(valeur_du_stock(&mut base, v), (100_000 + 4_200, 1), "{v:?}");

        // Un article qu'on ne suit pas ne vaut rien et ne manque pas (D36).
        suivi_stock::changer_suivi_stock_sur(&mut base, sucre.0.clone(), false, vec![]).unwrap();
        vendre(&mut base, &client, &sucre, 500.0, None);
        assert_eq!(valeur_du_stock(&mut base, v), (4_200, 1), "{v:?}");

        // Un magasin ferme : son stock est gele, hors des trois ecrans.
        depots::desactiver_depot_sur_base(&mut base, annexe, Some(true)).unwrap();
        assert_eq!(valeur_du_stock(&mut base, v), (0, 1), "{v:?}");
    }
}

// =====================================================================
//  D3 — les articles vendus par sac
// =====================================================================

#[test]
fn un_sac_compte_pour_ses_cinquante_kilos_dans_les_tops() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let (kilo, sac) = (article_unite(&mut base, "Sucre"), unite_de(&mut base, "Sucre", "sac 50kg"));
        prix_achat(&mut base, &kilo.0, 600);
        // 4 sacs a 35 000 et 10 kg a 800 : 148 000 F, 210 kg a 600.
        let vente = vendre(&mut base, &client, &sac, 4.0, None);
        vendre(&mut base, &client, &kilo, 10.0, None);
        let lire = |base: &mut Base| {
            let (r, t) = match v {
                Serveur => (
                    rapports::lire_rapport_top_articles_sur_base(base, DU.into(), AU.into(), None).unwrap(),
                    tableau_bord::lire_top_articles_sur(base).unwrap(),
                ),
                Fenetre => (
                    rapports::lire_rapport_top_articles(conn!(base), DU.into(), AU.into(), None).unwrap(),
                    tableau_bord::lire_top_articles(conn!(base)).unwrap(),
                ),
            };
            assert_eq!((&r[0]["ca"], &r[0]["qte_vendue"]), (&t[0]["ca"], &t[0]["qte_vendue"]), "{v:?} : rapport et tableau de bord");
            (r[0]["ca"].as_i64().unwrap(), r[0]["qte_vendue"].as_f64().unwrap(), r[0]["marge"].as_i64().unwrap())
        };
        assert_eq!(lire(&mut base), (148_000, 210.0, 148_000 - 126_000), "{v:?}");
        // Un sac revient : 35 000 F, 50 kg, et leur cout.
        let ligne = ligne_de(&mut base, &vente);
        rendre(&mut base, v, &vente, &ligne, 1.0, "avoir_conserve");
        assert_eq!(lire(&mut base), (113_000, 160.0, 113_000 - 96_000), "{v:?}");
    }
}

// =====================================================================
//  I4 — ce que les clients doivent
// =====================================================================

/// Ce que doit ce client, par tous les ecrans qui le disent. Le reste de
/// la base ne doit rien : les totaux valent donc le sien.
fn creance(base: &mut Base, v: V, client: &str) -> i64 {
    let (comptoir, clients, etat, bord, rapport, top, mois, relances) = match v {
        Serveur => (
            comptoir::lire_clients_avec_creances_sur(base).unwrap(),
            pagination::lire_clients_pagines_sur_base(base, 0, 100, None, false, None, None).unwrap(),
            creances::lire_etat_creances_global_sur_base(base).unwrap(),
            tableau_bord::lire_resume_dashboard_sur(base, None).unwrap(),
            rapports::lire_rapport_creances_sur_base(base).unwrap(),
            rapports::lire_rapport_top_clients_sur_base(base, DU.into(), AU.into(), None).unwrap(),
            rapports::lire_rapport_ca_mensuel_sur_base(base, None).unwrap(),
            relances::lire_creances_relances_sur_base(base, None).unwrap(),
        ),
        Fenetre => (
            comptoir::lire_clients_avec_creances(conn!(base)).unwrap(),
            pagination::lire_clients_pagines(conn!(base), 0, 100, None, false, None, None).unwrap(),
            creances::lire_etat_creances_global(conn!(base)).unwrap(),
            tableau_bord::lire_resume_dashboard(conn!(base), None).unwrap(),
            rapports::lire_rapport_creances(conn!(base)).unwrap(),
            rapports::lire_rapport_top_clients(conn!(base), DU.into(), AU.into(), None).unwrap(),
            rapports::lire_rapport_ca_mensuel(conn!(base), None).unwrap(),
            relances::lire_creances_relances(conn!(base), None).unwrap(),
        ),
    };
    let (cahier, fiche, magasins, stats) = match v {
        Serveur => (
            journal::lire_journal_du_jour_sur_base(base, None, None).unwrap(),
            pieces::lire_fiche_client_sur_base(base, client.into()).unwrap(),
            depots::lire_resume_par_depot_sur_base(base, None, None).unwrap(),
            relances::lire_stats_relances_sur_base(base).unwrap(),
        ),
        Fenetre => (
            journal::lire_journal_du_jour(conn!(base), None, None).unwrap(),
            pieces::lire_fiche_client(conn!(base), client.into()).unwrap(),
            depots::lire_resume_par_depot(conn!(base), None, None).unwrap(),
            relances::lire_stats_relances(conn!(base)).unwrap(),
        ),
    };
    let de = |l: &[Value], cle: &str| l.iter().find(|c| c["id"] == client).map(|c| c[cle].as_i64().unwrap()).unwrap_or(0);
    let somme = |l: &[Value], cle: &str| l.iter().map(|x| x[cle].as_i64().unwrap()).sum::<i64>();
    let attendu = etat["total_general"].as_i64().unwrap();
    assert_eq!(de(&comptoir, "total_creances"), attendu, "{v:?} : le comptoir");
    assert_eq!(de(clients["donnees"].as_array().unwrap(), "total_creances"), attendu, "{v:?} : la liste des clients");
    assert_eq!(bord["total_creances"], attendu, "{v:?} : le tableau de bord");
    assert_eq!(rapport.as_object().unwrap().values().map(|t| t["montant"].as_i64().unwrap()).sum::<i64>(), attendu, "{v:?} : le rapport des créances");
    assert_eq!(de(&top, "creances"), attendu, "{v:?} : le palmarès des clients");
    assert_eq!(somme(&mois, "creances"), attendu, "{v:?} : le chiffre du mois");
    assert_eq!(somme(&relances, "reste"), attendu, "{v:?} : les relances");
    assert_eq!(cahier["totaux"]["impayes"], attendu, "{v:?} : le cahier du jour");
    assert_eq!(fiche["stats"]["encours"], attendu, "{v:?} : la fiche du client");
    assert_eq!(somme(&magasins, "impaye"), attendu, "{v:?} : le comparatif des magasins");
    assert_eq!((stats["montant_en_jeu"].as_i64(), stats["total_creances"].as_i64()), (Some(attendu), Some(relances.len() as i64)), "{v:?} : l'en-tête des relances");
    assert_eq!(bord["nb_creances_ouvertes"].as_i64().unwrap(), relances.len() as i64, "{v:?} : leur nombre");
    attendu
}

#[test]
fn une_vente_annulee_ou_irrecouvrable_n_est_une_creance_nulle_part() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        vendre(&mut base, &client, &sucre, 5.0, Some((1_000, "especes")));
        assert_eq!(creance(&mut base, v, &client), 3_000, "{v:?}");

        let perdue = vendre(&mut base, &client, &sucre, 4.0, None);
        assert_eq!(creance(&mut base, v, &client), 6_200, "{v:?}");
        chantiers::marquer_irrecouvrable_sur_base(&mut base, perdue, "parti".into()).unwrap();
        assert_eq!(creance(&mut base, v, &client), 3_000, "{v:?} : irrécouvrable");

        let piece = facture(&mut base, &client, vec![lp(&sucre, 10.0, 800, 0.0)], 0.0);
        valider(&mut base, v, &piece, "credit");
        assert_eq!(creance(&mut base, v, &client), 11_000, "{v:?}");
        match v {
            Serveur => pieces::annuler_facture_par_avoir_sur_base(&mut base, piece, None, Some("avoir".into()), None),
            Fenetre => pieces::annuler_facture_par_avoir(conn!(base), piece, None, Some("avoir".into()), None),
        }
        .expect("annuler");
        assert_eq!(creance(&mut base, v, &client), 3_000, "{v:?} : annulée");

        // Un ancien residu de 5 F ne se reclame nulle part (D41).
        let vieille = vendre(&mut base, &client, &sucre, 1.0, Some((795, "especes")));
        base.executer("UPDATE vente SET statut = 'partiellement_payee' WHERE id = ?1", &parametres![vieille]).unwrap();
        assert_eq!(creance(&mut base, v, &client), 3_000, "{v:?} : résidu");
    }
}

// =====================================================================
//  A6 — la session d'un reglement, c'est quand on l'a saisi
// =====================================================================

fn hier() -> String {
    (chrono::Local::now().date_naive() - chrono::Duration::days(1)).format("%Y-%m-%d").to_string()
}

fn solde(base: &mut Base) -> i64 {
    caisse::lire_resume_caisse_sur(base).unwrap()["solde_theorique"].as_i64().unwrap()
}

#[test]
fn annuler_un_reglement_antidate_defait_sa_ligne_de_caisse() {
    for v in versions() {
        let mut base = base_avec_demo();
        ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let vente = vendre(&mut base, &client, &sucre, 5.0, None);
        creances::regler_creance_datee_sur_base(&mut base, vente.clone(), 3_000, "especes".into(), None, Some(hier())).unwrap();
        assert_eq!(solde(&mut base), 3_000);
        let p = base.lire_une("SELECT id FROM paiement WHERE vente_id = ?1", &parametres![vente.clone()], |r| r.get::<String>(0)).unwrap().unwrap();
        match v {
            Serveur => creances::annuler_reglement_sur_base(&mut base, p, "erreur de saisie".into(), false, None),
            Fenetre => creances::annuler_reglement(conn!(base), p, "erreur de saisie".into(), false, None),
        }
        .unwrap();
        assert_eq!((solde(&mut base), du(&mut base, &vente)), (0, 4_000), "{v:?} : le tiroir n'attend plus cet argent");
    }
}

#[test]
fn un_reglement_d_une_caisse_deja_comptee_ne_bouge_plus_le_tiroir() {
    for v in versions() {
        let mut base = base_avec_demo();
        let session = ouvrir_caisse(&mut base);
        let client = client_reel(&mut base);
        let sucre = article_unite(&mut base, "Sucre");
        let vente = vendre(&mut base, &client, &sucre, 5.0, None);
        creances::regler_creance_sur_base(&mut base, vente.clone(), 3_000, "especes".into(), None).unwrap();
        caisse::fermer_session_caisse_sur(&mut base, session, 3_000).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        ouvrir_caisse(&mut base);
        let p = base.lire_une("SELECT id FROM paiement WHERE vente_id = ?1", &parametres![vente.clone()], |r| r.get::<String>(0)).unwrap().unwrap();
        match v {
            Serveur => creances::annuler_reglement_sur_base(&mut base, p, "erreur".into(), false, None),
            Fenetre => creances::annuler_reglement(conn!(base), p, "erreur".into(), false, None),
        }
        .unwrap();
        assert_eq!(solde(&mut base), 0, "{v:?}");
    }
}

#[test]
fn annuler_un_versement_antidate_au_fournisseur_le_rend_au_tiroir() {
    for v in versions() {
        let mut base = base_avec_demo();
        caisse::ouvrir_session_caisse_sur(&mut base, 10_000, "patron".into()).unwrap();
        let f = fournisseur(&mut base, "Grossiste");
        let annuler = |base: &mut Base| {
            let p = base
                .lire_une("SELECT id FROM paiement_fournisseur WHERE montant > 0 ORDER BY cree_le DESC", &[], |r| r.get::<String>(0))
                .unwrap()
                .unwrap();
            match v {
                Serveur => fournisseurs::annuler_paiement_fournisseur_sur_base(base, p, "erreur de saisie".into(), false, None),
                Fenetre => fournisseurs::annuler_paiement_fournisseur(conn!(base), p, "erreur de saisie".into(), false, None),
            }
            .unwrap();
        };
        argent::regler_dette_fournisseur_datee_sur_base(&mut base, f.clone(), 4_000, "especes".into(), None, None, Some(hier())).unwrap();
        assert_eq!(solde(&mut base), 6_000);
        annuler(&mut base);
        assert_eq!(solde(&mut base), 10_000, "{v:?}");

        // Une avance d'une caisse deja comptee, imputee depuis sur une
        // facture : elle n'a pas ete saisie aujourd'hui pour autant.
        let mut base = base_avec_demo();
        let session = caisse::ouvrir_session_caisse_sur(&mut base, 10_000, "patron".into()).unwrap();
        let f = fournisseur(&mut base, "Grossiste");
        argent::regler_dette_fournisseur_datee_sur_base(&mut base, f.clone(), 4_000, "especes".into(), None, None, None).unwrap();
        caisse::fermer_session_caisse_sur(&mut base, session, 6_000).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        caisse::ouvrir_session_caisse_sur(&mut base, 6_000, "patron".into()).unwrap();
        let sucre = article_unite(&mut base, "Sucre");
        gescom_noyau::achats::enregistrer_achat_sur_base(
            &mut base, Some(f.clone()), None,
            vec![gescom_noyau::achats::LigneAchat { article_id: sucre.0, unite_vente_id: sucre.1, quantite: 10.0, facteur: 1.0, prix_achat: 500 }],
            Some("credit".into()), None, None, None, None, None,
        )
        .unwrap();
        let now = gescom_noyau::utils::maintenant_iso();
        let reparties = match v {
            Serveur => argent::reallouer_globaux_sur(&mut base, &f, &now),
            Fenetre => argent::reallouer_globaux(conn!(base), &f, &now),
        };
        assert!(reparties.is_ok(), "{v:?}");
        assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM paiement_fournisseur WHERE montant > 0 AND piece_id IS NOT NULL", &[]), 1, "{v:?}");
        annuler(&mut base);
        assert_eq!(solde(&mut base), 6_000, "{v:?} : le tiroir a déjà été compté");
    }
}

// =====================================================================
//  A11 — le plafond de remboursement juge l'argent qui sort
// =====================================================================

#[test]
fn garder_un_avoir_ou_echanger_ne_depasse_aucun_plafond_de_remboursement() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let (sucre, riz) = (article_unite(&mut base, "Sucre"), article_unite(&mut base, "Riz local"));
    let fanta = auth::creer_utilisateur_sur_base(
        &mut base, "Fanta".into(), "fanta".into(), None, "fanta-secret".into(), "caissier".into(), "test".into(),
    )
    .unwrap();
    plafonds::definir_role_sur(&mut base, "caissier", Plafonds { remboursement_max: Some(5_000), ..Default::default() }).unwrap();
    let vente = vendre(&mut base, &client, &sucre, 30.0, Some((24_000, "especes")));
    let ligne = ligne_de(&mut base, &vente);
    let _g = gescom_noyau::auteur::poser(&fanta);
    let mut geste = |mode: &str, quantite: f64, pris: Vec<ArticlePris>, reliquat: Option<&str>| {
        let rendu = vec![ArticleRendu { ligne_vente_id: ligne.clone(), quantite }];
        retours::enregistrer_retour_groupe_sur_base(&mut base, vente.clone(), rendu, mode.into(), None, pris, reliquat.map(Into::into), None)
    };
    let du_riz = |quantite: f64| vec![ArticlePris { article_id: riz.0.clone(), unite_vente_id: riz.1.clone(), quantite }];
    // Aucun billet ne sort : permis.
    geste("avoir_conserve", 10.0, vec![], None).expect("8 000 F en avoir");
    geste("echange", 9.0, du_riz(12.0), None).expect("7 200 F de sucre contre 7 200 F de riz");
    // Echange dont 600 F sortent : sous le plafond, meme si 7 200 reviennent.
    geste("echange", 3.0, du_riz(3.0), Some("remboursement")).expect("600 F sortent");
    // Les billets, eux, se jugent toujours.
    assert!(geste("remboursement", 7.0, vec![], None).is_err(), "5 600 F sortiraient");
    assert!(geste("echange", 8.0, du_riz(1.0), Some("remboursement")).is_err(), "5 800 F sortiraient");
    geste("remboursement", 6.0, vec![], None).expect("4 800 F");
    drop(_g);
    assert_eq!(livre(&mut base, "especes"), 24_000 - 600 - 4_800);
    assert_eq!(avoirs::total_avoirs_client_sur_base(&mut base, client).unwrap(), 8_000);
}

// =====================================================================
//  Le detecteur
// =====================================================================

#[test]
fn tout_passe_le_detecteur() {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = client_reel(&mut base);
    let sucre = article_unite(&mut base, "Sucre");
    let vente = vendre(&mut base, &client, &sucre, 5.0, None);
    base.auditer(true);
    let cle = uuid::Uuid::new_v4().to_string();
    let depot = depot_defaut(&mut base);
    for _ in 0..2 {
        argent::creer_vente_avec_cle_sur_base(
            &mut base, Some(cle.clone()), client.clone(), depot.clone(), "credit".into(), vec![ligne_vendue(&sucre, &depot, 1.0)],
            None, Some(100), None, None, None,
        )
        .expect("vente");
        argent::creer_facture_depuis_vente_sur_base(&mut base, cle.clone(), client.clone(), "credit".into(), None).expect("facture");
    }
    let piece = facture(&mut base, &client, vec![lp(&sucre, 2000.0, 15, 0.18)], 3.0);
    valider(&mut base, Serveur, &piece, "credit");
    papier(&mut base, Serveur, &piece);
    dans_la_liste(&mut base, Serveur, &piece);
    pieces::lire_toutes_pieces_fournisseur_sur_base(&mut base, None, None, None, None, None, None).expect("fournisseurs");
    valeur_du_stock(&mut base, Serveur);
    creance(&mut base, Serveur, &client);
    tableau_bord::lire_top_articles_sur(&mut base).expect("top");
    rapports::lire_rapport_top_articles_sur_base(&mut base, DU.into(), AU.into(), None).expect("top");
    creances::regler_creance_datee_sur_base(&mut base, vente.clone(), 1_000, "especes".into(), None, Some(hier())).expect("régler");
    let dossier = base.dossier().to_string();
    let p = base
        .lire_une("SELECT id FROM paiement WHERE vente_id = ?1 AND dossier_id = ?2", &parametres![vente, dossier], |r| r.get::<String>(0))
        .unwrap()
        .unwrap();
    creances::annuler_reglement_sur_base(&mut base, p, "erreur".into(), false, None).expect("annuler");
}
