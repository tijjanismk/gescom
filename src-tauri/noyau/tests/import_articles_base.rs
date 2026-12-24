//! Lot 1 de la revue du 20/11/2026 (F2, F3, F4) : l'import d'articles
//! refuse au lieu de deviner, sur les deux moteurs et dans les deux
//! versions (`Base` et la fenetre).
//!
//! - une colonne absente ne s'ecrit pas : le facteur, la TVA, l'unite
//!   d'un article existant restent ce qu'ils sont ;
//! - un montant qui peut se lire de deux facons refuse sa ligne ;
//! - un export dont la ligne de titres a ete effacee refuse le fichier.
//!
//!   cargo test -p gescom-noyau --test import_articles_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test import_articles_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::base::Base;
use gescom_noyau::catalogue_csv;
use gescom_noyau::parametres;
use serde_json::Value;

const ENTETE: &str = "Nom;Categorie;Unite;Facteur;Prix;Prix achat;TVA %;Code barre;Stock;Suivre le stock;Seuil";

/// Les deux versions de l'import jouent les memes scenarios. Celle de la
/// fenetre n'existe que sur SQLite.
#[derive(Clone, Copy, Debug)]
enum Version {
    Serveur,
    Fenetre,
}

fn versions() -> Vec<Version> {
    if std::env::var("GESCOM_PG").is_ok() {
        vec![Version::Serveur]
    } else {
        vec![Version::Serveur, Version::Fenetre]
    }
}

fn importer(base: &mut Base, v: Version, csv: &str) -> Result<Value, String> {
    match v {
        Version::Serveur => catalogue_csv::importer_articles_csv_sur_base(base, csv.into(), Some(true), true, false),
        Version::Fenetre => catalogue_csv::importer_articles_csv(base.sqlite_mut().unwrap(), csv.into(), Some(true)),
    }
}

/// Du riz en kg (650 F) et en sac de 50 kg (30 000 F), TVA 18 %, achete
/// 500 F, 100 kg en stock.
fn boutique_au_riz(v: Version) -> Base {
    let mut base = base_avec_demo();
    let r = importer(
        &mut base,
        v,
        &format!("{ENTETE}\nRiz brise;Cereales;kg;1;650;500;18;;100;oui;\nRiz brise;Cereales;Sac;50;30000;500;18;;100;oui;"),
    )
    .unwrap();
    assert_eq!(r["nb_erreurs"], 0, "{v:?} {r}");
    base
}

/// (libelle, facteur, prix) des unites d'un article, les petites d'abord.
fn unites(base: &mut Base, nom: &str) -> Vec<(String, f64, i64)> {
    base.lire_plusieurs(
        "SELECT u.libelle, u.facteur, u.prix_reference FROM unite_vente u
         JOIN article a ON a.id = u.article_id WHERE a.nom = ?1 ORDER BY u.facteur, u.libelle",
        &parametres![nom],
        |r| Ok((r.get::<String>(0)?, r.get::<f64>(1)?, r.get::<i64>(2)?)),
    )
    .unwrap()
}

/// (taux de TVA, dernier prix d'achat, stock) d'un article.
fn article(base: &mut Base, nom: &str) -> (f64, Option<i64>, f64) {
    base.lire_une(
        "SELECT a.taux_tva_defaut, a.dernier_prix_achat,
                COALESCE((SELECT SUM(s.quantite) FROM stock_depot s WHERE s.article_id = a.id), 0)
         FROM article a WHERE a.nom = ?1",
        &parametres![nom],
        |r| Ok((r.get::<f64>(0)?, r.get::<Option<i64>>(1)?, r.get::<f64>(2)?)),
    )
    .unwrap()
    .unwrap()
}

fn riz_intact(base: &mut Base, v: Version, prix_kg: i64, prix_sac: i64) {
    assert_eq!(
        unites(base, "Riz brise"),
        vec![("kg".to_string(), 1.0, prix_kg), ("Sac".to_string(), 50.0, prix_sac)],
        "{v:?}"
    );
    assert_eq!(article(base, "Riz brise"), (0.18, Some(500), 100.0), "{v:?}");
}

// ---------------------------------------------------------------------
//  F2 : une colonne absente ne s'ecrit pas
// ---------------------------------------------------------------------

#[test]
fn un_fichier_de_prix_ne_touche_que_les_prix() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        // Le sac de 50 kg repassait a 1 kg, et la TVA a 0.
        let r = importer(&mut base, v, "Nom;Unite;Prix\nRiz brise;Sac;31000\nRiz brise;kg;700").unwrap();
        assert_eq!((r["mis_a_jour"].as_i64(), r["nb_erreurs"].as_i64()), (Some(2), Some(0)), "{v:?} {r}");
        riz_intact(&mut base, v, 700, 31_000);
        // Colonnes presentes, cellules vides : la meme chose.
        importer(&mut base, v, &format!("{ENTETE}\nRiz brise;;Sac;;32000;;;;;;")).unwrap();
        riz_intact(&mut base, v, 700, 32_000);
    }
}

#[test]
fn sans_unite_le_prix_est_celui_de_l_unite_de_base() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        let r = importer(&mut base, v, "Nom;Prix\nRiz brise;720").unwrap();
        assert_eq!(r["nb_erreurs"], 0, "{v:?} {r}");
        // Avant : une unite « unité » de plus, au facteur 1.
        riz_intact(&mut base, v, 720, 30_000);
    }
}

/// Une cellule vide et « kg » visent la meme unite : la seconde ligne est
/// un doublon (D44), elle n'ecrase pas la premiere.
#[test]
fn deux_lignes_pour_la_meme_unite_visee_sont_un_doublon() {
    let mut base = boutique_au_riz(Version::Serveur);
    let r = importer(&mut base, Version::Serveur, "Nom;Unite;Prix\nRiz brise;;700\nRiz brise;KG;800\nNeuf;;10\nNeuf;unité;20").unwrap();
    assert_eq!((r["mis_a_jour"].as_i64(), r["crees"].as_i64(), r["nb_erreurs"].as_i64()), (Some(1), Some(1), Some(2)), "{r}");
    assert!(r["erreurs"][0].as_str().unwrap().contains("doublon"), "{r}");
    riz_intact(&mut base, Version::Serveur, 700, 30_000);
}

#[test]
fn une_unite_nouvelle_sans_facteur_est_refusee() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        let r = importer(&mut base, v, "Nom;Unite;Prix\nRiz brise;Palette;900000").unwrap();
        assert_eq!((r["mis_a_jour"].as_i64(), r["nb_erreurs"].as_i64()), (Some(0), Some(1)), "{v:?} {r}");
        assert!(r["erreurs"][0].as_str().unwrap().contains("Facteur"), "{r}");
        riz_intact(&mut base, v, 650, 30_000);
        // Avec son facteur, elle s'ajoute.
        let r = importer(&mut base, v, "Nom;Unite;Facteur;Prix\nRiz brise;Palette;1000;600000").unwrap();
        assert_eq!(r["nb_erreurs"], 0, "{v:?} {r}");
        assert_eq!(unites(&mut base, "Riz brise").len(), 3, "{v:?}");
        assert_eq!(unites(&mut base, "Riz brise")[2], ("Palette".to_string(), 1000.0, 600_000));
    }
}

#[test]
fn un_export_reimporte_ne_change_rien() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        let csv = catalogue_csv::exporter_articles_csv_sur_base(&mut base).unwrap();
        let r = importer(&mut base, v, &csv).unwrap();
        assert_eq!((r["crees"].as_i64(), r["nb_erreurs"].as_i64()), (Some(0), Some(0)), "{v:?} {r}");
        riz_intact(&mut base, v, 650, 30_000);
        assert_eq!(catalogue_csv::exporter_articles_csv_sur_base(&mut base).unwrap(), csv, "{v:?}");
    }
}

/// La boutique a vendu a decouvert : l'export porte « -5 ». Le stock d'un
/// article existant n'est pas lu, la ligne passe et il ne bouge pas.
#[test]
fn un_export_avec_un_stock_negatif_se_reimporte() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        let depot = depot_defaut(&mut base);
        let dossier = base.dossier().to_string();
        base.executer(
            "INSERT INTO mouvement_stock (id, article_id, depot_id, type_mouvement, quantite_delta, date_mouvement, cree_le, dossier_id)
             SELECT 'decouvert', id, ?1, 'sortie', -105, '2026-12-24', '2026-12-24', ?2 FROM article WHERE nom = 'Riz brise'",
            &parametres![depot, dossier],
        )
        .unwrap();
        let csv = catalogue_csv::exporter_articles_csv_sur_base(&mut base).unwrap();
        assert!(csv.contains(";-5;"), "{csv}");
        let r = importer(&mut base, v, &csv).unwrap();
        assert_eq!(r["nb_erreurs"], 0, "{v:?} {r}");
        assert_eq!(article(&mut base, "Riz brise").2, -5.0, "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  F3 : un nombre qui se lit de deux facons refuse sa ligne
// ---------------------------------------------------------------------

#[test]
fn un_montant_ambigu_ou_negatif_refuse_la_ligne() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        for (brut, lu) in [("12 500", 12_500), ("12.500", 12_500), ("600,00", 600), ("13\u{a0}000 F", 13_000), ("1 250 000 FCFA", 1_250_000)] {
            let r = importer(&mut base, v, &format!("Nom;Unite;Prix\nRiz brise;Sac;{brut}")).unwrap();
            assert_eq!(r["nb_erreurs"], 0, "{v:?} {brut} : {r}");
            riz_intact(&mut base, v, 650, lu);
        }
        let avant = unites(&mut base, "Riz brise");
        for brut in ["-500", "+500", "12,500", "12,5", "12.50", "6 50", "1.5e3", "0", "abc", "12500 USD", "99999999999"] {
            let r = importer(&mut base, v, &format!("Nom;Unite;Prix\nRiz brise;Sac;{brut}")).unwrap();
            assert_eq!((r["mis_a_jour"].as_i64(), r["nb_erreurs"].as_i64()), (Some(0), Some(1)), "{v:?} {brut} : {r}");
            assert!(r["erreurs"][0].as_str().unwrap().contains(brut), "{v:?} {brut} : {r}");
        }
        assert_eq!(unites(&mut base, "Riz brise"), avant, "{v:?}");
    }
}

#[test]
fn les_autres_nombres_illisibles_refusent_aussi_la_ligne() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        let avant = compter(&mut base, "SELECT COUNT(*) FROM article", &[]);
        let categories = compter(&mut base, "SELECT COUNT(*) FROM categorie", &[]);
        for (colonne, brut) in [
            ("Prix achat", "-500"),
            ("Prix achat", "500,5"),
            ("Facteur", "0"),
            ("Facteur", "-2"),
            ("Facteur", "douze"),
            ("TVA %", "650"),
            ("TVA %", "-18"),
            ("TVA %", "dix-huit"),
            ("Stock", "-10"),
            ("Stock", "NaN"),
            ("Stock", "beaucoup"),
        ] {
            let r = importer(&mut base, v, &format!("Nom;Categorie;Prix;{colonne}\nNeuf;Jamais vue;1000;{brut}")).unwrap();
            assert_eq!((r["crees"].as_i64(), r["nb_erreurs"].as_i64()), (Some(0), Some(1)), "{v:?} {colonne} {brut} : {r}");
            let e = r["erreurs"][0].as_str().unwrap();
            assert!(e.contains(brut) && e.contains(colonne), "{v:?} : {e}");
        }
        assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM article", &[]), avant, "{v:?}");
        assert_eq!(compter(&mut base, "SELECT COUNT(*) FROM categorie", &[]), categories, "jugee avant toute ecriture");
        // Ce qui se lit : « 18% », « 1 » (un pour cent, pas cent), « 2,5 ».
        importer(&mut base, v, "Nom;Prix;TVA %;Stock\nA;1000;18%;2,5\nB;1000;1;0").unwrap();
        assert_eq!(article(&mut base, "A"), (0.18, None, 2.5), "{v:?}");
        assert_eq!(article(&mut base, "B").0, 0.01, "{v:?}");
    }
}

// ---------------------------------------------------------------------
//  F4 : un export sans sa ligne de titres
// ---------------------------------------------------------------------

#[test]
fn un_export_sans_ses_titres_est_refuse_en_entier() {
    for v in versions() {
        let mut base = boutique_au_riz(v);
        let csv = catalogue_csv::exporter_articles_csv_sur_base(&mut base).unwrap();
        let sans_titres: String = csv.lines().skip(1).collect::<Vec<_>>().join("\n");
        let avant = csv.clone();
        // Le facteur etait lu comme prix, le prix d'achat comme TVA.
        let e = importer(&mut base, v, &sans_titres).unwrap_err();
        assert!(e.contains("titres") && e.contains("Nom;Categorie;Unite;Facteur;Prix"), "{v:?} : {e}");
        assert_eq!(catalogue_csv::exporter_articles_csv_sur_base(&mut base).unwrap(), avant, "{v:?} : rien d'ecrit");

        // L'ordre v1.3, huit colonnes au plus, se lit toujours — meme avec
        // les points-virgules qu'Excel laisse au bout.
        let r = importer(&mut base, v, "Mil;Cereales;Sac;9000;7000;0;;5;;;").unwrap();
        assert_eq!(r["crees"], 1, "{v:?} {r}");
    }
}

#[test]
fn tout_passe_le_detecteur() {
    let mut base = boutique_au_riz(Version::Serveur);
    base.auditer(true);
    importer(&mut base, Version::Serveur, "Nom;Prix\nRiz brise;720").unwrap();
    importer(&mut base, Version::Serveur, "Nom;Unite;Facteur;Prix\nRiz brise;Palette;1000;600000\nRiz brise;Lot;;5").unwrap();
}
