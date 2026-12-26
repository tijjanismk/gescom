//! Point d'entrée Tauri — la fenêtre et ses commandes à elle.
//!
//! La fenêtre n'a pas de base et ne connaît aucune règle de métier : ses
//! écrans parlent au serveur (`src/lib/pont.ts`). Ici, seulement ce qui
//! n'a de sens que sur cette machine : imprimer, ouvrir un fichier, le
//! rôle du poste. La liste est la même que `pont.ts::LOCALES`.

mod garde;
mod impression;
mod reseau;

/// Le dossier de donnees de la fenetre : `poste.json` (son role, son
/// empreinte). La fenetre n'y ouvre plus de base (lot E.13, 27/10/2026) ;
/// un `gescom.db` deja present y reste, intact — c'est aussi la base par
/// defaut du serveur de ce poste (`role_poste::dossier_donnees`).
///
/// En build de debogage, `GESCOM_DONNEES` le remplace : le banc d'ecran
/// pilote la vraie fenetre monoposte sur un dossier jetable, sans jamais
/// ouvrir celui du proprietaire (`%APPDATA%\ml.gescom.app`). Un
/// executable livre ignore la variable : on ne redirige pas la base
/// d'une boutique par l'environnement.
pub(crate) fn dossier_donnees(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("GESCOM_DONNEES").filter(|d| !d.is_empty()) {
        return Ok(std::path::PathBuf::from(d));
    }
    app.path().app_data_dir().map_err(|e| format!("Répertoire de données introuvable : {e}"))
}

use tauri::Manager;

pub fn run() {
    // Avant TOUT le reste : Gescom s'installe, il ne se copie pas.
    // Placé ici et pas dans `setup` — une copie lancée depuis une clé
    // USB doit s'arrêter sans avoir rien touché.
    garde::exiger_installation();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        // Rien d'autre : une commande de métier ajoutée ici ne serait pas
        // jugée par le serveur (droits, dossier, exercice). Elle va dans
        // `serveur/src/socle.rs`.
        .invoke_handler(tauri::generate_handler![
            impression::imprimer_facture,
            impression::imprimer_piece,
            impression::ouvrir_avec_systeme,
            reseau::lire_config_reseau,
            reseau::definir_config_reseau,
            reseau::tester_serveur,
            reseau::demarrer_serveur_local,
            // 27/10/2026 : « Rechercher le serveur » (diffusion UDP).
            reseau::rechercher_serveurs,
        ])
        .run(tauri::generate_context!())
        .expect("Erreur lors du démarrage de l'application");
}