//! Une base SQLite creee par une version LIVREE, ouverte par le vrai
//! serveur d'aujourd'hui (revue du 20/11/2026, F1 et F12).
//!
//! Toutes nos bases d'essai sont neuves : elles naissent de `schema.sql`,
//! completes. Une colonne ajoutee la mais oubliee dans la migration ne
//! s'y voit pas — elle ne manque que chez le client deja installe. Ici
//! on part de la base que la version d'alors laissait (`schemas_anciens/` :
//! son schema puis ses propres migrations), et on compare a une base neuve.
//!
//! `--promouvoir` passe par toute la preparation de la base (migrations,
//! amorcage, integrite) puis s'arrete : pas de port, pas d'attente.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;

const VERSIONS: &[(&str, &str)] = &[
    ("v1.0.0", include_str!("schemas_anciens/v1.0.0.sql")),
    ("v1.2.0", include_str!("schemas_anciens/v1.2.0.sql")),
    ("v1.12.0", include_str!("schemas_anciens/v1.12.0.sql")),
    // Les installeurs du 28/10/2026 : `avance` existe, sans `nature`.
    ("2026-10-28", include_str!("schemas_anciens/2026-10-28.sql")),
];

/// Des colonnes que `schema.sql` cree par erreur et que rien ne lit ni
/// n'ecrit : leur absence d'une ancienne base ne change rien.
const SANS_USAGE: &[&str] = &["journal.annule_paiement_id"];

struct Bac(PathBuf);

impl Bac {
    fn nouveau(nom: &str) -> Bac {
        let d = std::env::temp_dir().join(format!("gescom_ancienne_{}_{nom}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Bac(d)
    }
    fn base(&self) -> PathBuf {
        self.0.join("gescom.db")
    }
}

impl Drop for Bac {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Le vrai serveur prepare cette base, puis s'arrete.
fn mettre_a_jour(base: &Path) -> Result<(), String> {
    let o = Command::new(env!("CARGO_BIN_EXE_gescom-serveur"))
        .args(["--base", &base.to_string_lossy(), "--promouvoir", "admin"])
        .env("GESCOM_DECOUVERTE_PORT", "0")
        .env("GESCOM_DEMO", "1")
        .env("GESCOM_DONNEES", base.parent().unwrap())
        .env("GESCOM_SERVEUR_JSON", base.with_file_name("absent.json"))
        .output()
        .expect("lancer gescom-serveur");
    if o.status.success() {
        Ok(())
    } else {
        Err(format!("{:?} : {}", o.status.code(), String::from_utf8_lossy(&o.stderr)))
    }
}

/// Tables et colonnes, puis index : ce dont le code a besoin.
fn structure(base: &Path) -> BTreeSet<String> {
    let c = Connection::open(base).unwrap();
    let liste = |sql: &str| -> Vec<String> {
        c.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    };
    let mut s: BTreeSet<String> = liste(
        "SELECT m.name || '.' || t.name FROM sqlite_master m, pragma_table_info(m.name) t
         WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%'",
    )
    .into_iter()
    .collect();
    s.extend(liste("SELECT 'index ' || name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL"));
    s
}

/// Ce qu'une base de cette version n'a pas recu, ou `None`.
fn ce_qui_manque(version: &str, schema: &str, attendu: &BTreeSet<String>) -> Option<String> {
    let bac = Bac::nouveau(version);
    Connection::open(bac.base()).unwrap().execute_batch(schema).unwrap();
    if let Err(e) = mettre_a_jour(&bac.base()) {
        return Some(format!("{version} : le serveur ne démarre pas — {e}"));
    }
    let ici = structure(&bac.base());
    let manque: Vec<_> = attendu.difference(&ici).filter(|c| !SANS_USAGE.contains(&c.as_str())).collect();
    (!manque.is_empty()).then(|| format!("{version} : il manque {manque:?}"))
}

#[test]
fn une_base_de_chaque_version_livree_recoit_tout_ce_qu_a_une_base_neuve() {
    let neuve = Bac::nouveau("neuve");
    mettre_a_jour(&neuve.base()).expect("base neuve");
    let attendu = structure(&neuve.base());

    // Chaque version a son dossier et son processus : ensemble, elles
    // prennent le temps de la plus lente.
    let problemes: Vec<String> = std::thread::scope(|s| {
        let fils: Vec<_> = VERSIONS.iter().map(|(v, schema)| s.spawn(|| ce_qui_manque(v, schema, &attendu))).collect();
        fils.into_iter().filter_map(|f| f.join().unwrap()).collect()
    });
    assert!(problemes.is_empty(), "{}", problemes.join("\n"));
}

/// F1, comme chez le client : une avance donnee avec la version du 28/10,
/// puis la mise a jour. L'avance reste une avance, et un pret se donne.
#[test]
fn les_avances_d_avant_la_mise_a_jour_restent_et_un_pret_se_donne() {
    use gescom_noyau::{avances, base::Base, prets};

    let bac = Bac::nouveau("avances");
    {
        let c = Connection::open(bac.base()).unwrap();
        c.execute_batch(include_str!("schemas_anciens/2026-10-28.sql")).unwrap();
        c.execute_batch(&format!(
            "INSERT INTO employe (id, dossier_id, nom, fonction, cree_le, modifie_le)
             VALUES ('e1', '{d}', 'Awa', 'Vendeuse', '2026-10-01', '2026-10-01');
             INSERT INTO avance (id, dossier_id, employe_id, montant, moyen, date_avance, cree_le)
             VALUES ('a1', '{d}', 'e1', 40000, 'especes', '2026-10-28', '2026-10-28');",
            d = gescom_noyau::dossiers::DOSSIER_DEFAUT
        ))
        .unwrap();
    }
    mettre_a_jour(&bac.base()).unwrap();

    let mut base = Base::ouvrir(&bac.base().to_string_lossy()).unwrap();
    let liste = avances::lister_sur(&mut base, None, true).expect("les avances se lisent");
    assert_eq!(liste.len(), 1);
    assert_eq!(liste[0]["montant"], 40_000);
    assert_eq!(avances::en_cours_sur(&mut base, "e1").unwrap(), 40_000);
    assert!(prets::lister_sur(&mut base, None, true).unwrap().is_empty(), "l'ancienne avance n'est pas un pret");
    let s = prets::Saisie { mensualite: Some(10_000), ..Default::default() };
    prets::preter_sur(&mut base, "e1".into(), 50_000, s).expect("un pret se donne");
    assert_eq!(avances::en_cours_sur(&mut base, "e1").unwrap(), 40_000, "le pret ne gonfle pas l'avance");
}
