//! G2 (revue du 20/11/2026), par le vrai binaire : un `serveur.json` qui
//! ne se lit pas arrete le serveur. Avant, il etait ignore, et le service
//! demarrait sur une base vide. `GESCOM_SERVEUR_JSON` et `GESCOM_DONNEES`
//! (build de debogage) remplacent `ProgramData` et `AppData`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const ILLISIBLE: Option<i32> = Some(3);

struct Bac(PathBuf);

impl Bac {
    fn nouveau(nom: &str) -> Bac {
        let d = std::env::temp_dir().join(format!("gescom_illisible_{}_{nom}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("poste")).unwrap();
        std::fs::create_dir_all(d.join("Donn\u{e9}es")).unwrap();
        Bac(d)
    }
    fn conf(&self) -> PathBuf {
        self.0.join("serveur.json")
    }
    fn journal(&self) -> String {
        std::fs::read_to_string(self.0.join("poste").join("gescom.log")).unwrap_or_default()
    }
    /// Lance, et n'attend pas toujours : un serveur qui se mettrait a
    /// servir la mauvaise base ne rendrait jamais la main.
    fn lancer(&self, args: &[&str]) -> Output {
        let mut enfant = Command::new(env!("CARGO_BIN_EXE_gescom-serveur"))
            .args(args)
            .env("GESCOM_DECOUVERTE_PORT", "0")
            .env("GESCOM_SERVEUR_JSON", self.conf())
            .env("GESCOM_DONNEES", self.0.join("poste"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let debut = Instant::now();
        while enfant.try_wait().unwrap().is_none() {
            if debut.elapsed() > Duration::from_secs(30) {
                let _ = enfant.kill();
                let _ = enfant.wait();
                panic!("le serveur tourne encore : il sert une base");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        enfant.wait_with_output().unwrap()
    }
}

impl Drop for Bac {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn erreur(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

/// Ce qu'on a trouve ou fabrique chez un client, plus le fichier vide
/// d'une coupure de courant.
fn mauvais() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("antislash", b"{\"base\": \"D:\\Gescom\\gescom.db\", \"port\": 40000}".to_vec()),
        ("ansi", b"{\"base\": \"D:/Donn\xe9es/gescom.db\", \"port\": 40000}".to_vec()),
        ("vide", Vec::new()),
        ("base_nombre", b"{\"base\": 12, \"port\": 40000}".to_vec()),
    ]
}

#[test]
fn l_installeur_sait_avant_de_rien_changer() {
    let bac = Bac::nouveau("verifier");
    assert_eq!(bac.lancer(&["--verifier-configuration"]).status.code(), Some(0), "pas de fichier : rien a dire");
    std::fs::write(bac.conf(), "\u{feff}{\"port\": 40001}").unwrap();
    assert_eq!(bac.lancer(&["--verifier-configuration"]).status.code(), Some(0));
    for (cas, octets) in mauvais() {
        std::fs::write(bac.conf(), &octets).unwrap();
        let o = bac.lancer(&["--verifier-configuration"]);
        assert_eq!(o.status.code(), ILLISIBLE, "{cas} : {}", erreur(&o));
        assert!(erreur(&o).contains("serveur.json"), "{cas} : {}", erreur(&o));
        assert_eq!(std::fs::read(bac.conf()).unwrap(), octets, "{cas} : le fichier n'est pas touche");
    }
}

#[test]
fn le_raccourci_du_poste_ne_sert_pas_une_autre_base_a_la_place() {
    let bac = Bac::nouveau("raccourci");
    std::fs::write(bac.conf(), b"{\"base\": \"D:\\Gescom\\gescom.db\"}").unwrap();
    // Comme le raccourci de demarrage, puis comme la fenetre (avec --port).
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    for args in [vec!["--hote", "127.0.0.1"], vec!["--hote", "127.0.0.1", "--port", &port]] {
        let o = bac.lancer(&args);
        assert_eq!(o.status.code(), ILLISIBLE, "{args:?} : {}", erreur(&o));
    }
    assert!(!bac.0.join("poste").join("gescom.db").exists(), "aucune base n'est creee");
    assert!(bac.journal().contains("Serveur non démarré"), "{}", bac.journal());
    assert!(!bac.journal().contains("ATTENTION"), "pas de base a cote : rien a signaler");

    // Celle que les versions d'avant servaient a la place : la nommer,
    // sinon corriger le chemin menerait a une base vide.
    std::fs::write(bac.0.join("gescom.db"), b"x").unwrap();
    bac.lancer(&["--hote", "127.0.0.1"]);
    let j = bac.journal();
    assert!(j.contains("ATTENTION") && j.contains("/gescom.db\""), "{j}");
}

#[test]
fn la_reprise_ne_devine_pas_la_base_du_service() {
    let bac = Bac::nouveau("reprise");
    std::fs::write(bac.conf(), b"{\"base\": \"D:\\Gescom\\gescom.db\"}").unwrap();
    let o = bac.lancer(&["--reprendre", "poste.db", "--examiner"]);
    assert_eq!(o.status.code(), ILLISIBLE, "{}", erreur(&o));
}

#[test]
fn le_premier_reglage_garde_les_accents_et_ne_remplace_rien() {
    let bac = Bac::nouveau("ecrire");
    let base = bac.0.join("Donn\u{e9}es").join("gescom.db");
    let base = base.to_string_lossy().to_string();
    let args = ["--ecrire-configuration", "--port", "40007", "--base", &base];
    let o = bac.lancer(&args);
    assert!(o.status.success(), "{}", erreur(&o));
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(bac.conf()).unwrap()).unwrap();
    assert_eq!((v["base"].as_str(), v["port"].as_i64()), (Some(base.as_str()), Some(40007)));
    assert_eq!(bac.lancer(&["--verifier-configuration"]).status.code(), Some(0));

    let avant = std::fs::read(bac.conf()).unwrap();
    assert!(!bac.lancer(&["--ecrire-configuration", "--base", "autre.db"]).status.success());
    assert_eq!(std::fs::read(bac.conf()).unwrap(), avant);
}

/// L'installeur et le programme se parlent par des options et un code :
/// les deux copies doivent suivre.
#[test]
fn l_installeur_et_le_script_font_ce_que_le_lot_promet() {
    let racine = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../outils");
    let nsi = std::fs::read_to_string(racine.join("installeur_serveur.nsi")).unwrap();
    assert!(nsi.starts_with('\u{feff}'), "sans BOM, makensis lit les accents de travers");
    assert!(nsi.contains("--verifier-configuration") && nsi.contains("--ecrire-configuration"));
    assert!(nsi.contains("${ElseIf} $0 == 3"));
    assert!(!nsi.lines().any(|l| l.trim_start().starts_with("FileWrite")), "FileWrite ecrit en ANSI");
    let essai = nsi.find("Call EssayerLeNouveauServeur").unwrap();
    assert!(essai < nsi.find("sc.exe stop").unwrap(), "essayer AVANT d'arreter l'ancien serveur");

    // G1, G4 : rien n'est desinstalle ni efface avant d'installer.
    let ps1 = std::fs::read_to_string(racine.join("mettre-a-jour-poste.ps1")).unwrap();
    assert!(ps1.starts_with('\u{feff}'), "sans BOM, PowerShell 5.1 lit les accents de travers");
    for interdit in ["Remove-Item", "UninstallString", "_?="] {
        assert!(!ps1.contains(interdit), "{interdit}");
    }
}
