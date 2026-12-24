//! Les fichiers de reglage (`serveur.json`, `poste.json`) : absent, lu,
//! ou ILLISIBLE — trois cas, jamais deux (revue du 20/11/2026, G2, G9).
//!
//! Un fichier illisible etait pris pour un fichier absent. Pour
//! `serveur.json`, le service demarrait alors sur la base par defaut,
//! vide, et le commercant concluait que ses donnees avaient disparu. Pour
//! `poste.json`, un fichier tenu un instant par un antivirus etait
//! remplace par un neuf : role, adresse et empreinte perdus.
//!
//! La regle : seul « le fichier n'existe pas » autorise a prendre les
//! defauts. Tout le reste s'arrete, le dit, et n'ecrit rien.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

/// Le contenu d'un fichier de reglage : un objet JSON.
pub type Objet = serde_json::Map<String, Value>;

/// Pourquoi un fichier qui existe n'a pas pu servir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Illisible {
    /// Il n'a pas pu etre ouvert (tenu par un antivirus, droits). Cela
    /// peut passer tout seul : reessayer a un sens.
    Acces(String),
    /// Il s'ouvre, mais ce qu'il contient ne se lit pas. Reessayer ne
    /// changera rien : il faut le corriger.
    Contenu(String),
}

impl Illisible {
    pub fn message(&self) -> &str {
        match self {
            Illisible::Acces(m) | Illisible::Contenu(m) => m,
        }
    }
}

/// Juge le contenu d'un fichier de reglage. Pur : ni disque, ni chemin.
pub fn juger(octets: &[u8]) -> Result<Objet, String> {
    let texte = std::str::from_utf8(octets).map_err(|_| {
        "il n'est pas enregistré en UTF-8 (un accent, souvent). Au Bloc-notes : Enregistrer sous, Encodage UTF-8"
            .to_string()
    })?;
    // Le Bloc-notes peut y laisser un BOM : ce n'est pas une erreur.
    let texte = texte.trim_start_matches('\u{feff}');
    if texte.trim_matches(|c: char| c.is_whitespace() || c == '\0').is_empty() {
        // Ce que laisse une coupure de courant pendant une ecriture.
        return Err("il est vide".to_string());
    }
    match serde_json::from_str::<Value>(texte) {
        Ok(Value::Object(o)) => Ok(o),
        Ok(_) => Err("il doit commencer par { et finir par }".to_string()),
        Err(e) => Err(format!(
            "erreur à la ligne {}, colonne {} (dans un chemin Windows, écrire / ou \\\\, jamais un seul \\)",
            e.line(),
            e.column()
        )),
    }
}

/// Lit un fichier de reglage. `Ok(None)` : il n'existe pas, et c'est le
/// seul cas ou l'appelant peut prendre ses defauts.
pub fn lire(chemin: &Path) -> Result<Option<Objet>, Illisible> {
    let mut essai = 0;
    let octets = loop {
        match std::fs::read(chemin) {
            Ok(o) => break o,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            // Un antivirus tient un fichier qu'il examine : une seconde
            // suffit d'ordinaire.
            Err(_) if essai < 5 => {
                essai += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => {
                return Err(Illisible::Acces(format!("{} n'a pas pu être ouvert : {e}.", chemin.display())))
            }
        }
    };
    juger(&octets)
        .map(Some)
        .map_err(|raison| Illisible::Contenu(format!("{} est illisible : {raison}.", chemin.display())))
}

/// La cle `base` de `serveur.json`. Absente ou vide : `None`, le defaut.
/// Presente mais pas un texte : une erreur — servir la base par defaut a
/// la place de celle qu'on a voulu ecrire est ce que cette regle interdit.
pub fn base_ecrite(o: &Objet) -> Result<Option<String>, String> {
    match o.get("base") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(b)) if b.trim().is_empty() => Ok(None),
        Some(Value::String(b)) => Ok(Some(b.trim().to_string())),
        Some(_) => Err("la clé « base » n'est pas un texte entre guillemets".to_string()),
    }
}

/// Ecrit sans jamais laisser un fichier a moitie ecrit : d'abord un
/// fichier temporaire a cote, puis on le renomme par-dessus l'ancien (un
/// renommage dans le meme dossier est atomique sous Windows comme
/// ailleurs). Une coupure de courant au mauvais moment laisse l'ancien
/// fichier, ou le nouveau — jamais une moitie.
pub fn ecrire(chemin: &Path, contenu: &str) -> Result<(), String> {
    if let Some(dossier) = chemin.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dossier)
            .map_err(|e| format!("Dossier {} impossible à créer : {e}", dossier.display()))?;
    }
    let temporaire = chemin.with_extension(format!("json.{}.tmp", std::process::id()));
    let ecrit = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&temporaire)?;
        f.write_all(contenu.as_bytes())?;
        f.sync_all()
    })();
    if let Err(e) = ecrit {
        let _ = std::fs::remove_file(&temporaire);
        return Err(format!("Écriture de {} impossible : {e}", temporaire.display()));
    }
    std::fs::rename(&temporaire, chemin).map_err(|e| {
        let _ = std::fs::remove_file(&temporaire);
        format!("Remplacement de {} impossible : {e}", chemin.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dossier(nom: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("gescom_reglage_{}_{nom}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn un_reglage_se_lit_avec_ou_sans_bom() {
        assert_eq!(juger(b"{\"port\": 40001}").unwrap()["port"], 40001);
        assert_eq!(juger("\u{feff}{\"port\": 40001}\r\n".as_bytes()).unwrap()["port"], 40001);
        assert!(juger(b"{}").unwrap().is_empty());
    }

    #[test]
    fn ce_qui_ne_se_lit_pas_le_dit() {
        // Un antislash non double : « \G » n'existe pas en JSON.
        let e = juger(b"{\n  \"base\": \"D:\\Gescom\\gescom.db\"\n}").unwrap_err();
        assert!(e.contains("ligne 2"), "{e}");
        // Ce que l'installeur ecrivait pour « D:/Donnees » avec un accent.
        let e = juger(b"{ \"base\": \"D:/Donn\xe9es/gescom.db\" }").unwrap_err();
        assert!(e.contains("UTF-8"), "{e}");
        for vide in [&b""[..], b"  \r\n", b"\0\0\0\0"] {
            assert_eq!(juger(vide).unwrap_err(), "il est vide");
        }
        assert!(juger(b"[1]").is_err());
        assert!(juger(b"{\"port\": 40000").is_err());
    }

    #[test]
    fn absent_n_est_pas_illisible() {
        let d = dossier("trois_cas");
        let f = d.join("serveur.json");
        assert_eq!(lire(&f), Ok(None));
        std::fs::write(&f, "{ pas du json").unwrap();
        assert!(matches!(lire(&f), Err(Illisible::Contenu(m)) if m.contains("serveur.json")));
        // Il existe, mais ne s'ouvre pas comme un fichier : ce n'est pas
        // « absent » non plus.
        let tenu = d.join("tenu.json");
        std::fs::create_dir(&tenu).unwrap();
        assert!(matches!(lire(&tenu), Err(Illisible::Acces(_))));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn la_base_ecrite_est_un_texte_ou_une_erreur() {
        let lue = |t: &str| base_ecrite(&juger(t.as_bytes()).unwrap());
        assert_eq!(lue("{\"base\": \" D:/Gescom/gescom.db \"}"), Ok(Some("D:/Gescom/gescom.db".to_string())));
        assert_eq!(lue("{}"), Ok(None));
        assert_eq!(lue("{\"base\": \"\"}"), Ok(None));
        assert!(lue("{\"base\": 12}").is_err());
    }
}
