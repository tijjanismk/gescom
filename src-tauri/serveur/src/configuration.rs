//! `serveur.json` : ou il est, comment il se reecrit (27/10/2026).
//!
//! Le fichier du service Windows (D12), `%ProgramData%\Gescom\serveur.json`.
//! Le service le lit en entier ; un serveur lance a la main sans `--port`
//! ni `--hote` y lit son port et son ecoute — c'est ce qui permet au
//! panneau Reseau de la console de les changer, et au serveur relance de
//! les reprendre.
//!
//! En build de debogage, `GESCOM_SERVEUR_JSON` remplace le chemin : un
//! test ne doit jamais ecrire dans le vrai `ProgramData` du poste. Sans
//! elle, un serveur de debogage REFUSE d'ecrire (il lit seulement) — un
//! essai oublie ne reconfigure pas le serveur de la boutique.

use std::path::{Path, PathBuf};

use gescom_noyau::fichier_reglage::{self, Illisible, Objet};

/// La variable qui remplace le chemin, en debogage seulement.
pub const VARIABLE: &str = "GESCOM_SERVEUR_JSON";

/// Le chemin remplace par `GESCOM_SERVEUR_JSON` (debogage seulement).
fn remplacement() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(c) = std::env::var_os(VARIABLE).filter(|c| !c.is_empty()) {
        return Some(PathBuf::from(c));
    }
    None
}

/// Le fichier de configuration du serveur de ce poste, ou `None` hors de
/// Windows (pas de `ProgramData`, pas de service).
pub fn chemin() -> Option<PathBuf> {
    if let Some(c) = remplacement() {
        return Some(c);
    }
    #[cfg(windows)]
    {
        Some(crate::service::chemin_configuration())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Le reglage du serveur : absent (`None`), lu, ou une erreur qui le dit.
/// Un fichier illisible n'est JAMAIS pris pour un fichier absent : les
/// defauts mettraient le serveur sur une base vide (revue du 20/11/2026,
/// G2).
pub fn lire_reglage() -> Result<Option<Objet>, Illisible> {
    match chemin() {
        Some(c) => fichier_reglage::lire(&c),
        None => Ok(None),
    }
}

/// Ce qu'on dit quand le serveur s'arrete sur un reglage illisible.
///
/// Jusqu'au 24/12/2026, ce reglage etait ignore, et le serveur servait
/// `gescom.db` a cote de lui : les ventes d'un client dans ce cas y sont.
/// Lui dire de corriger le chemin, sans plus, le menerait sur une base
/// vide. On nomme donc cette base quand elle existe.
pub fn refus_illisible(e: &Illisible) -> String {
    let avis = chemin()
        .and_then(|c| Some(c.parent()?.join("gescom.db")))
        .filter(|b| b.exists())
        .map(|b| {
            format!(
                " ATTENTION : une base existe dans {0} ; c'est sans doute elle que le serveur servait jusqu'ici. \
                 Dans le doute, l'appeler dans la clé base : \"base\": \"{1}\".",
                b.display(),
                b.to_string_lossy().replace('\\', "/")
            )
        })
        .unwrap_or_default();
    format!(
        "{} Gescom Serveur ne démarre pas : il servirait une base qui n'est pas la vôtre. Rien n'a été \
         effacé. Corriger ce fichier au Bloc-notes, puis relancer le service (sc start GescomServeur).{avis}",
        e.message()
    )
}

/// La base que sert le service de ce poste : la cle `base` de
/// `serveur.json`, sinon `gescom.db` a cote de ce fichier (dans
/// `C:\ProgramData\Gescom` sur un poste livre). `None` hors de Windows, et
/// en debogage sans `GESCOM_SERVEUR_JSON` : un essai ne doit jamais viser
/// la vraie base du service (D54, `--reprendre`). Un reglage illisible est
/// une erreur : on ne sait pas quelle base c'est.
pub fn base_du_service() -> Result<Option<String>, String> {
    if cfg!(debug_assertions) && remplacement().is_none() {
        return Ok(None);
    }
    let Some(fichier) = chemin() else { return Ok(None) };
    let ecrite = match fichier_reglage::lire(&fichier).map_err(|e| e.message().to_string())? {
        Some(o) => fichier_reglage::base_ecrite(&o).map_err(|e| format!("{} : {e}.", fichier.display()))?,
        None => None,
    };
    Ok(ecrite.or_else(|| Some(fichier.parent()?.join("gescom.db").to_string_lossy().to_string())))
}

/// `--ecrire-configuration` : le premier reglage, ecrit par l'installeur.
/// NSIS l'ecrivait lui-meme, en ANSI : un dossier accentue donnait un
/// fichier illisible. Jamais par-dessus un reglage en place.
pub fn ecrire_premiere(base: &str, port: u16) -> Result<PathBuf, String> {
    let chemin = ecriture_permise()?;
    if chemin.exists() {
        return Err(format!("{} existe déjà : il n'est pas remplacé.", chemin.display()));
    }
    let texte = serde_json::to_string_pretty(&serde_json::json!({ "base": base, "port": port })).map_err(|e| e.to_string())?;
    ecrire(&chemin, &format!("{texte}\n"))?;
    Ok(chemin)
}

/// `--restaurer` sans `--base` sur un ordinateur qui a Gescom Serveur
/// (D54) : deux bases possibles, celle du service et celle du compte qui
/// tape la commande. On ne choisit pas a sa place — restaurer sur la
/// mauvaise remplacerait une base qu'on ne visait pas.
pub fn refus_restaurer_sans_base(fichier: &str, configuration: &Path, base_service: Option<&str>, base_poste: &str) -> String {
    let service = base_service.map(str::to_string).unwrap_or_else(|| "<la clé base de serveur.json>".to_string());
    format!(
        "Gescom Serveur est installé sur cet ordinateur ({}) : dire avec --base quelle base restaurer.\n\
         \n\
         La base du service (l'arrêter d'abord : sc stop GescomServeur, puis sc start GescomServeur après) :\n\
         \x20 gescom-serveur --restaurer \"{fichier}\" --base \"{service}\"\n\
         \n\
         La base de ce compte Windows (le poste qui travaille seul) :\n\
         \x20 gescom-serveur --restaurer \"{fichier}\" --base \"{base_poste}\"",
        configuration.display()
    )
}

/// Peut-on ECRIRE ce fichier depuis ce binaire ? Livre : oui. Debogage :
/// seulement quand le chemin est remplace (voir l'en-tete).
pub fn ecriture_permise() -> Result<PathBuf, String> {
    if cfg!(debug_assertions) && remplacement().is_none() {
        return Err(format!(
            "Build de débogage : le serveur n'écrit pas le vrai serveur.json de ce poste. \
             Poser {VARIABLE} sur un fichier d'essai."
        ));
    }
    chemin().ok_or_else(|| "Ce système n'a pas de fichier de configuration du serveur.".to_string())
}

/// Le contenu actuel, `None` s'il n'existe pas. Une erreur de lecture
/// autre que « absent » est rendue : on ne reecrit pas un fichier qu'on
/// n'a pas pu lire.
pub fn lire(chemin: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(chemin) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Lecture de {} impossible : {e}", chemin.display())),
    }
}

/// Remplace le fichier d'un coup (`noyau::fichier_reglage::ecrire`).
pub fn ecrire(chemin: &Path, contenu: &str) -> Result<(), String> {
    fichier_reglage::ecrire(chemin, contenu).map_err(|e| {
        format!(
            "{e} (droits du dossier ? le service écrit sous LocalSystem, un serveur lancé à la main sous \
             le compte de la session)."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_ecriture_remplace_d_un_coup_et_ne_laisse_rien_derriere() {
        let dossier = std::env::temp_dir().join(format!("gescom_conf_{}", std::process::id()));
        let fichier = dossier.join("serveur.json");
        assert_eq!(lire(&fichier).unwrap(), None);
        ecrire(&fichier, "{\"port\": 40000}\n").unwrap();
        ecrire(&fichier, "{\"port\": 40001}\n").unwrap();
        assert_eq!(lire(&fichier).unwrap().as_deref(), Some("{\"port\": 40001}\n"));
        let restes: Vec<_> = std::fs::read_dir(&dossier).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(restes.len(), 1, "{restes:?}");
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn restaurer_sans_base_nomme_les_deux_bases() {
        let t = refus_restaurer_sans_base(
            r"D:\copie.db",
            Path::new(r"C:\ProgramData\Gescom\serveur.json"),
            Some(r"C:\ProgramData\Gescom\gescom.db"),
            r"C:\Users\Awa\AppData\Roaming\ml.gescom.app\gescom.db",
        );
        assert!(t.contains(r#"--restaurer "D:\copie.db" --base "C:\ProgramData\Gescom\gescom.db""#), "{t}");
        assert!(t.contains(r#"--base "C:\Users\Awa\AppData\Roaming\ml.gescom.app\gescom.db""#), "{t}");
        assert!(t.contains("sc stop GescomServeur"), "{t}");
        let sans = refus_restaurer_sans_base("x", Path::new("serveur.json"), None, "p");
        assert!(sans.contains("clé base de serveur.json"), "{sans}");
    }
}
