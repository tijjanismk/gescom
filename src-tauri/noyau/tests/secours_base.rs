//! D73 : un mot de passe oublie, sur les deux moteurs.
//!
//!   cargo test -p gescom-noyau --test secours_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test secours_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::base::Base;
use gescom_noyau::{auth, parametres, postes, roles, secours, sessions};

const PATRON: &str = "admin123";

fn id_de(base: &mut Base, pseudo: &str) -> String {
    base.lire_une("SELECT utilisateur_id FROM utilisateur_auth WHERE pseudo = ?1", &parametres![pseudo], |r| r.get::<String>(0))
        .unwrap()
        .unwrap()
}

fn compte(base: &mut Base, pseudo: &str, role: &str) -> String {
    let par = id_de(base, "admin");
    auth::creer_utilisateur_sur_base(base, pseudo.to_uppercase(), pseudo.into(), None, "depart-2026".into(), role.into(), par).unwrap()
}

fn entre(base: &mut Base, pseudo: &str, mdp: &str) -> bool {
    auth::connexion_sur(base, pseudo.into(), mdp.into()).is_ok()
}

fn a_changer(base: &mut Base, pseudo: &str) -> bool {
    base.lire_une("SELECT doit_changer_mdp FROM utilisateur_auth WHERE pseudo = ?1", &parametres![pseudo], |r| r.get::<i64>(0))
        .unwrap()
        .unwrap()
        != 0
}

fn session(base: &mut Base, utilisateur: &str) -> String {
    let p = postes::inscrire_ou_retrouver_sur(base, "Caisse", "secours-1", "caisse", None).unwrap();
    sessions::ouvrir_sur(base, &p.id, utilisateur).unwrap().0
}

fn fermee(base: &mut Base, session: &str) -> bool {
    matches!(sessions::etat_sur(base, session), sessions::Etat::Revoquee)
}

fn au_journal(base: &mut Base, evenement: &str) -> i64 {
    let dossier = base.dossier().to_string();
    base.lire_une("SELECT COUNT(*) FROM journal WHERE type_evenement = ?1 AND dossier_id = ?2", &parametres![evenement, dossier], |r| {
        r.get::<i64>(0)
    })
    .unwrap()
    .unwrap()
}

/// Un code, ecrit sur son papier : cree puis confirme.
fn code_de(base: &mut Base, pseudo: &str, mdp: &str) -> String {
    let id = id_de(base, pseudo);
    let r = secours::creer_code_sur(base, &id, mdp).unwrap();
    secours::confirmer_code_sur(base, &id, r["cree_le"].as_str().unwrap()).unwrap();
    r["code"].as_str().unwrap().to_string()
}

fn code_du_patron(base: &mut Base) -> String {
    code_de(base, "admin", PATRON)
}

#[test]
fn le_code_rend_la_main_au_patron_une_seule_fois() {
    let mut base = base_avec_demo();
    let patron = id_de(&mut base, "admin");
    assert_eq!(secours::lire_code_sur(&mut base, &patron).unwrap()["cree_le"], serde_json::Value::Null);
    let code = code_du_patron(&mut base);
    assert!(secours::lire_code_sur(&mut base, &patron).unwrap()["cree_le"].is_string());
    let ouverte = session(&mut base, &patron);

    // Tape a la main : minuscules, sans tirets.
    let tape = code.to_lowercase().replace('-', " ");
    let r = secours::reprendre_avec_code_sur(&mut base, "admin", &tape, "Nouveau-2026").unwrap();
    assert_eq!(r["pseudo"], "admin");
    assert!(entre(&mut base, "admin", "Nouveau-2026"));
    assert!(!entre(&mut base, "admin", PATRON), "l'ancien ne vaut plus");
    assert!(!a_changer(&mut base, "admin"), "il vient de le choisir");
    assert!(fermee(&mut base, &ouverte), "qui etait entre ressort");
    assert_eq!(au_journal(&mut base, "mot_de_passe_repris"), 1);

    // Le code employe est mort ; celui qu'on a recu en echange marche.
    assert!(secours::reprendre_avec_code_sur(&mut base, "admin", &code, "Encore-2026").is_err());
    let neuf = r["nouveau_code"].as_str().unwrap().to_string();
    assert_ne!(neuf, code);
    secours::reprendre_avec_code_sur(&mut base, "admin", &neuf, "Encore-2026").unwrap();
    assert!(entre(&mut base, "admin", "Encore-2026"));
}

#[test]
fn un_refus_ne_dit_pas_pourquoi_et_ne_change_rien() {
    let mut base = base_avec_demo();
    let mut messages = std::collections::HashSet::new();
    // Personne n'a de code.
    messages.insert(secours::reprendre_avec_code_sur(&mut base, "admin", "K7QF-3MRT-9XWD-2010", "Nouveau-2026").unwrap_err());
    let code = code_du_patron(&mut base);
    for (qui, quoi) in [("inconnu", code.as_str()), ("employe", code.as_str()), ("admin", "K7QF-3MRT-9XWD-2010"), ("admin", ""), ("", "")] {
        messages.insert(secours::reprendre_avec_code_sur(&mut base, qui, quoi, "Nouveau-2026").unwrap_err());
    }
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(entre(&mut base, "admin", PATRON));

    // Un mauvais mot de passe ne consomme pas le code.
    for faible in ["123", "admin123", "admin"] {
        assert!(secours::reprendre_avec_code_sur(&mut base, "admin", &code, faible).is_err(), "{faible}");
    }
    secours::reprendre_avec_code_sur(&mut base, "admin", &code, "Nouveau-2026").unwrap();
}

#[test]
fn le_code_se_demande_avec_son_mot_de_passe_et_seul_le_patron_en_a_un() {
    let mut base = base_avec_demo();
    let patron = id_de(&mut base, "admin");
    let employe = id_de(&mut base, "employe");
    assert!(secours::creer_code_sur(&mut base, &patron, "faux").unwrap_err().contains("incorrect"));
    assert!(secours::creer_code_sur(&mut base, &employe, "employe123").unwrap_err().contains("patron"));
    assert_eq!(secours::lire_code_sur(&mut base, &employe).unwrap()["possible"], false);
    assert_eq!(secours::lire_code_sur(&mut base, &patron).unwrap()["possible"], true);

    // Un second code tue le premier.
    let premier = code_du_patron(&mut base);
    let second = code_du_patron(&mut base);
    assert!(secours::reprendre_avec_code_sur(&mut base, "admin", &premier, "Nouveau-2026").is_err());
    // Le code ne se lit nulle part, ni avec ni sans tirets.
    let range = base.lire_une("SELECT valeur FROM config_app WHERE cle = ?1", &parametres![format!("secours:{patron}")], |r| r.get::<String>(0)).unwrap().unwrap();
    assert!(!range.contains(&second) && !range.contains(&second.replace('-', "")), "{range}");

    // Un associe qui n'est plus patron ne revient pas par son vieux code.
    let associe = compte(&mut base, "associe", "patron");
    let code = code_de(&mut base, "associe", "depart-2026");
    base.executer("UPDATE utilisateur SET role_id = (SELECT id FROM role WHERE nom = 'employe') WHERE id = ?1", &parametres![associe]).unwrap();
    assert!(secours::reprendre_avec_code_sur(&mut base, "associe", &code, "Nouveau-2026").is_err());
}

#[test]
fn un_compte_desactive_ne_revient_pas_par_son_code() {
    let mut base = base_avec_demo();
    let associe = compte(&mut base, "associe", "patron");
    let code = code_de(&mut base, "associe", "depart-2026");
    auth::activer_utilisateur_sur(&mut base, &associe, false).unwrap();
    assert!(secours::reprendre_avec_code_sur(&mut base, "associe", &code, "Nouveau-2026").is_err());
}

#[test]
fn le_patron_remet_le_mot_de_passe_d_un_vendeur() {
    let mut base = base_avec_demo();
    let patron = id_de(&mut base, "admin");
    let awa = compte(&mut base, "awa", "caissier");
    let ouverte = session(&mut base, &awa);
    assert!(!a_changer(&mut base, "awa"));

    let r = secours::reinitialiser_sur(&mut base, &patron, PATRON, &awa, "awa-2027").unwrap();
    assert_eq!((r["pseudo"].as_str(), r["sessions_fermees"].as_i64()), (Some("awa"), Some(1)));
    assert!(!entre(&mut base, "awa", "depart-2026") && entre(&mut base, "awa", "awa-2027"));
    assert!(a_changer(&mut base, "awa") && fermee(&mut base, &ouverte));
    assert_eq!(au_journal(&mut base, "mot_de_passe_reinitialise"), 1);

    // Le provisoire ne se garde pas : le patron le connait.
    assert!(auth::changer_mot_de_passe_sur(&mut base, awa.clone(), "awa-2027".into(), "awa-2027".into()).is_err());
    auth::changer_mot_de_passe_sur(&mut base, awa.clone(), "awa-2027".into(), "a-moi-seule".into()).unwrap();
    assert!(!a_changer(&mut base, "awa"));

    for faible in ["123", "admin123", "awa"] {
        assert!(secours::reinitialiser_sur(&mut base, &patron, PATRON, &awa, faible).is_err(), "{faible}");
    }
    assert!(entre(&mut base, "awa", "a-moi-seule"), "un refus ne change rien");
}

#[test]
fn un_gerant_ne_prend_pas_la_place_du_patron() {
    let mut base = base_avec_demo();
    roles::creer_role_sur_base(&mut base, "gerant".into(), None, vec!["utilisateurs:gerer".into(), "ventes:creer".into()]).unwrap();
    let (patron, gerant, awa) = (id_de(&mut base, "admin"), compte(&mut base, "gerant", "gerant"), compte(&mut base, "awa", "caissier"));
    assert!(secours::reinitialiser_sur(&mut base, &gerant, "depart-2026", &patron, "Voleur-2026").unwrap_err().contains("tous les droits"));
    assert!(entre(&mut base, "admin", PATRON));
    secours::reinitialiser_sur(&mut base, &gerant, "depart-2026", &awa, "awa-2027").unwrap();
    // Ni son propre compte (l'ancien mot de passe est exige ailleurs)…
    assert!(secours::reinitialiser_sur(&mut base, &patron, PATRON, &patron, "Nouveau-2026").is_err());
    // … ni le compte de secours.
    let secret = compte(&mut base, "technicien", "patron");
    auth::promouvoir_superadmin_sur(&mut base, "technicien").unwrap();
    assert!(secours::reinitialiser_sur(&mut base, &patron, PATRON, &secret, "Nouveau-2026").unwrap_err().contains("protégé"));
}

#[test]
fn devant_la_machine_le_technicien_remet_un_provisoire() {
    let mut base = base_avec_demo();
    let patron = id_de(&mut base, "admin");
    let perdu = code_du_patron(&mut base);
    let ouverte = session(&mut base, &patron);
    let dit = secours::reinitialiser_au_serveur_sur(&mut base, "admin").unwrap();
    let provisoire = dit.split("provisoire : ").nth(1).unwrap().lines().next().unwrap().to_string();
    assert!(entre(&mut base, "admin", &provisoire), "{dit}");
    assert!(a_changer(&mut base, "admin") && fermee(&mut base, &ouverte));
    // On vient justement parce que le papier est perdu : qui l'a trouve
    // n'entre pas.
    assert!(secours::reprendre_avec_code_sur(&mut base, "admin", &perdu, "Voleur-2026").is_err());
    assert!(secours::reinitialiser_au_serveur_sur(&mut base, "personne").unwrap_err().contains("personne"));
    // Le provisoire n'est ecrit nulle part ailleurs que sur l'ecran.
    let trace = base.lire_une("SELECT COUNT(*) FROM journal WHERE nouveau_valeur LIKE ?1", &parametres![format!("%{provisoire}%")], |r| r.get::<i64>(0)).unwrap();
    assert_eq!(trace, Some(0));
}

/// Le courant coupe avant que le nouveau code soit ecrit : l'ancien papier
/// vaut encore, et l'ecran sait qu'il en manque un.
#[test]
fn l_ancien_papier_vaut_jusqu_a_ce_que_le_nouveau_soit_ecrit() {
    let mut base = base_avec_demo();
    let patron = id_de(&mut base, "admin");
    let ancien = code_du_patron(&mut base);
    let date = secours::lire_code_sur(&mut base, &patron).unwrap()["cree_le"].clone();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let neuf = secours::creer_code_sur(&mut base, &patron, PATRON).unwrap();
    let e = secours::lire_code_sur(&mut base, &patron).unwrap();
    assert_eq!((&e["cree_le"], e["attente"].as_bool()), (&date, Some(true)));

    // Confirmer autre chose que ce qu'on a sous les yeux : refuse.
    assert!(secours::confirmer_code_sur(&mut base, &patron, "2020-01-01T00:00:00.000").is_err());
    let r = secours::reprendre_avec_code_sur(&mut base, "admin", &ancien, "Nouveau-2026").unwrap();

    // Apres usage : aucun papier confirme, et les deux codes d'avant sont morts.
    let e = secours::lire_code_sur(&mut base, &patron).unwrap();
    assert!(e["cree_le"].is_null() && e["attente"] == true, "{e}");
    for mort in [ancien.as_str(), neuf["code"].as_str().unwrap()] {
        assert!(secours::reprendre_avec_code_sur(&mut base, "admin", mort, "Encore-2026").is_err());
    }
    for _ in 0..2 {
        secours::confirmer_code_sur(&mut base, &patron, r["cree_le"].as_str().unwrap()).unwrap();
    }
    let e = secours::lire_code_sur(&mut base, &patron).unwrap();
    assert!(e["cree_le"].is_string() && e["attente"] == false, "{e}");
    secours::reprendre_avec_code_sur(&mut base, "admin", r["nouveau_code"].as_str().unwrap(), "Encore-2026").unwrap();
}

#[test]
fn un_ecran_laisse_ouvert_ne_suffit_pas_a_remettre_un_mot_de_passe() {
    let mut base = base_avec_demo();
    let (patron, awa) = (id_de(&mut base, "admin"), compte(&mut base, "awa", "caissier"));
    assert!(secours::reinitialiser_sur(&mut base, &patron, "devine", &awa, "awa-2027").unwrap_err().contains("incorrect"));
    assert!(entre(&mut base, "awa", "depart-2026"));
    auth::activer_utilisateur_sur(&mut base, &awa, false).unwrap();
    assert!(secours::reinitialiser_sur(&mut base, &patron, PATRON, &awa, "awa-2027").unwrap_err().contains("désactivé"));
}

/// Le frere : caissier ici, patron de sa quincaillerie.
#[test]
fn etre_patron_d_un_seul_dossier_protege_le_compte_sans_donner_de_code() {
    let mut base = base_avec_demo();
    roles::creer_role_sur_base(&mut base, "gerant".into(), None, vec!["utilisateurs:gerer".into()]).unwrap();
    let (gerant, frere, patron) = (compte(&mut base, "gerant", "gerant"), compte(&mut base, "frere", "caissier"), id_de(&mut base, "admin"));
    let dossier = base.dossier().to_string();
    base.executer(
        "INSERT INTO utilisateur_dossier (utilisateur_id, dossier_id, role_id, cree_le) VALUES (?1, ?2, (SELECT id FROM role WHERE nom = 'patron'), '2026-12-26')",
        &parametres![frere.clone(), dossier.clone()],
    )
    .unwrap();
    assert!(secours::reinitialiser_sur(&mut base, &gerant, "depart-2026", &frere, "frere-2027").unwrap_err().contains("tous les droits"));
    assert_eq!(secours::lire_code_sur(&mut base, &frere).unwrap()["possible"], false);
    secours::reinitialiser_sur(&mut base, &patron, PATRON, &frere, "frere-2027").unwrap();

    // Un associe patron, ensuite limite a un dossier : son code s'eteint.
    let associe = compte(&mut base, "associe", "patron");
    let code = code_de(&mut base, "associe", "depart-2026");
    base.executer(
        "INSERT INTO utilisateur_dossier (utilisateur_id, dossier_id, role_id, cree_le) VALUES (?1, ?2, (SELECT id FROM role WHERE nom = 'patron'), '2026-12-26')",
        &parametres![associe, dossier],
    )
    .unwrap();
    assert!(secours::reprendre_avec_code_sur(&mut base, "associe", &code, "Nouveau-2026").is_err());
}

#[test]
fn choisir_son_mot_de_passe_ferme_la_session_de_qui_connaissait_le_provisoire() {
    let mut base = base_avec_demo();
    let (patron, awa) = (id_de(&mut base, "admin"), compte(&mut base, "awa", "caissier"));
    secours::reinitialiser_sur(&mut base, &patron, PATRON, &awa, "awa-2027").unwrap();
    let (autre, sienne) = (session(&mut base, &awa), session(&mut base, &awa));
    assert!(secours::refus_si_provisoire(&mut base, &awa, "creer_vente", true).is_some());
    assert!(secours::refus_si_provisoire(&mut base, &awa, "lire_articles", false).is_none());
    assert!(secours::refus_si_provisoire(&mut base, &awa, "changer_mot_de_passe", true).is_none());
    auth::changer_et_fermer_sur(&mut base, awa.clone(), "awa-2027".into(), "a-moi-seule".into(), &sienne).unwrap();
    assert!(fermee(&mut base, &autre) && !fermee(&mut base, &sienne));
    assert!(secours::refus_si_provisoire(&mut base, &awa, "creer_vente", true).is_none());
}

/// Un ancien compte desactive porte, comme identifiant, l'email du patron.
#[test]
fn un_compte_desactive_du_meme_nom_ne_barre_pas_le_patron() {
    let mut base = base_avec_demo();
    let par = id_de(&mut base, "admin");
    let vieux = auth::creer_utilisateur_sur_base(&mut base, "Vieux".into(), "patron@ici.ml".into(), None, "depart-2026".into(), "employe".into(), par).unwrap();
    base.executer("UPDATE utilisateur_auth SET email = 'patron@ici.ml' WHERE pseudo = 'admin'", &[]).unwrap();
    auth::activer_utilisateur_sur(&mut base, &vieux, false).unwrap();
    let code = code_du_patron(&mut base);
    secours::reprendre_avec_code_sur(&mut base, "patron@ici.ml", &code, "Nouveau-2026").unwrap();
    assert!(entre(&mut base, "admin", "Nouveau-2026"));
}
