//! Les scenarios du multiposte, joues sur une base en memoire.
//!
//! Ce sont les regles qu'on ne peut pas verifier a l'oeil : une session
//! revoquee doit tomber tout de suite, un poste desactive doit couper
//! ses sessions, et la caisse nominative — retiree en C.6 — reste
//! refusee. Chacune de ces erreurs se solde par un compte faux que
//! personne ne rattache a sa cause.

mod commun;

use commun::base_nue;

use gescom_noyau::base::Base;
use gescom_noyau::parametres;
use gescom_noyau::{caisses, persistance, postes, sessions};

fn base() -> Base {
    base_nue()
}

fn creer_utilisateur(base: &mut Base, id: &str, nom: &str, role: &str) {
    let maintenant = gescom_noyau::utils::maintenant_iso();
    base.executer(
        "INSERT INTO role (id, nom, cree_le, modifie_le)
         VALUES (?1, ?1, ?2, ?2) ON CONFLICT DO NOTHING", &parametres![role, maintenant.clone()])
    .unwrap();
    base.executer(
        "INSERT INTO utilisateur (id, nom, role_id, actif, cree_le, modifie_le)
         VALUES (?1, ?2, ?3, 1, ?4, ?4)", &parametres![id, nom, role, maintenant])
    .unwrap();
}

fn poste_test(base: &mut Base, nom: &str) -> String {
    postes::inscrire_ou_retrouver_sur(base, nom, &format!("emp-{nom}"), "caisse", None)
        .unwrap()
        .id
}

#[test]
fn un_poste_inscrit_deux_fois_reste_le_meme() {
    let mut base = base();
    let a = poste_test(&mut base, "Caisse 1");
    let b = poste_test(&mut base, "Caisse 1");
    // Sinon chaque redemarrage du poste ajouterait une ligne, et la
    // liste des machines du magasin deviendrait illisible en une
    // semaine.
    assert_eq!(a, b);
    assert_eq!(postes::lister_sur_base(&mut base).unwrap().len(), 1);
}

#[test]
fn une_session_ouverte_est_valide() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    let poste = poste_test(&mut base, "Caisse 1");
    let (session_id, jeton, _) = sessions::ouvrir_sur(&mut base, &poste, "u1").unwrap();

    // 64 caracteres hexadecimaux : 256 bits d'alea. Un jeton plus
    // court se devine.
    assert_eq!(jeton.len(), 64);
    assert!(matches!(
        sessions::etat_sur(&mut base, &session_id),
        sessions::Etat::Valide { .. }
    ));
    assert_eq!(sessions::lister_actives_sur(&mut base).unwrap().len(), 1);
}

#[test]
fn une_session_revoquee_tombe_immediatement() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    let poste = poste_test(&mut base, "Caisse 1");
    let (session_id, _, _) = sessions::ouvrir_sur(&mut base, &poste, "u1").unwrap();

    sessions::revoquer_sur(&mut base, &session_id, "patron").unwrap();
    assert!(matches!(
        sessions::etat_sur(&mut base, &session_id),
        sessions::Etat::Revoquee
    ));
    assert!(sessions::lister_actives_sur(&mut base).unwrap().is_empty());
}

#[test]
fn desactiver_un_poste_coupe_ses_sessions() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    let poste = poste_test(&mut base, "Caisse 1");
    let (session_id, _, _) = sessions::ouvrir_sur(&mut base, &poste, "u1").unwrap();

    postes::desactiver_sur_base(&mut base, &poste, "patron").unwrap();
    // Le poste disparait du magasin : sa session ne doit pas lui
    // survivre huit heures.
    assert!(matches!(
        sessions::etat_sur(&mut base, &session_id),
        sessions::Etat::Revoquee
    ));
}

#[test]
fn desactiver_un_utilisateur_coupe_sa_session() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    let poste = poste_test(&mut base, "Caisse 1");
    let (session_id, _, _) = sessions::ouvrir_sur(&mut base, &poste, "u1").unwrap();

    base.executer("UPDATE utilisateur SET actif = 0 WHERE id = 'u1'", &[])
        .unwrap();
    assert!(matches!(
        sessions::etat_sur(&mut base, &session_id),
        sessions::Etat::Revoquee
    ));
}

#[test]
fn une_session_expiree_ne_passe_plus() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    let poste = poste_test(&mut base, "Caisse 1");
    let (session_id, _, _) = sessions::ouvrir_sur(&mut base, &poste, "u1").unwrap();

    base.executer(
        "UPDATE session_reseau SET expire_le = '2000-01-01T00:00:00.000' WHERE id = ?1", &parametres![session_id.clone()])
    .unwrap();
    assert!(matches!(
        sessions::etat_sur(&mut base, &session_id),
        sessions::Etat::Expiree
    ));
}

#[test]
fn le_redemarrage_ferme_toutes_les_sessions() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    creer_utilisateur(&mut base, "u2", "Moussa", "employe");
    let p1 = poste_test(&mut base, "Caisse 1");
    let p2 = poste_test(&mut base, "Caisse 2");
    sessions::ouvrir_sur(&mut base, &p1, "u1").unwrap();
    sessions::ouvrir_sur(&mut base, &p2, "u2").unwrap();

    // La correspondance jeton -> session vit en memoire : apres un
    // redemarrage elle est perdue, et laisser les sessions « actives »
    // en base ferait mentir la liste des postes connectes.
    sessions::revoquer_toutes_sur(&mut base, "redemarrage").unwrap();
    assert!(sessions::lister_actives_sur(&mut base).unwrap().is_empty());
}

// =====================================================================
//  La caisse
// =====================================================================

fn ouvrir_caisse(base: &mut Base, id: &str, utilisateur: Option<&str>) {
    let maintenant = gescom_noyau::utils::maintenant_iso();
    base.executer(
        "INSERT INTO session_caisse
           (id, statut, fond_ouverture, ouvert_par, utilisateur_id, cree_le, modifie_le)
         VALUES (?1, 'ouverte', 0, ?2, ?2, ?3, ?3)", &parametres![id, utilisateur, maintenant])
    .unwrap();
}

#[test]
fn par_defaut_la_caisse_reste_unique() {
    let mut base = base();
    // Le v1 tenait pour acquis qu'il n'y a qu'un tiroir (D46). Une
    // migration qui changerait ce defaut obligerait chaque commercant
    // a ouvrir deux caisses pour un seul comptoir.
    assert!(!caisses::par_utilisateur_sur(&mut base));

    assert!(caisses::exiger_sur(&mut base, None).is_err());
    ouvrir_caisse(&mut base, "c1", None);
    assert_eq!(caisses::exiger_sur(&mut base, None).unwrap(), "c1");
    // Peu importe qui demande : c'est le tiroir du comptoir.
    assert_eq!(caisses::exiger_sur(&mut base, Some("u1")).unwrap(), "c1");
}

/// Lot C.6 : la caisse par utilisateur est retiree. Elle n'a jamais
/// marche (tous les appelants passent `None`, le mode actif aurait
/// refuse tout encaissement) : on la refuse net plutot que de la laisser
/// dormir.
#[test]
fn le_mode_nominatif_est_refuse_et_une_base_qui_l_a_garde_un_tiroir() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    creer_utilisateur(&mut base, "u2", "Moussa", "employe");

    let err = caisses::definir_par_utilisateur_sur(&mut base, true).unwrap_err();
    assert!(err.starts_with("MODE_CAISSE_INDISPONIBLE"), "{err}");
    assert!(!caisses::par_utilisateur_sur(&mut base));

    // Une base qui porte encore '1' (essai d'avant le retrait) : le
    // mode par defaut, un tiroir — celui d'Awa sert aussi a Moussa, et
    // une operation sans utilisateur n'est plus refusee.
    base.executer(
        "INSERT INTO config_app (cle, valeur) VALUES ('caisse_par_utilisateur', '1')
         ON CONFLICT(cle) DO UPDATE SET valeur = excluded.valeur", &[])
    .unwrap();
    assert!(!caisses::par_utilisateur_sur(&mut base));
    ouvrir_caisse(&mut base, "c-awa", Some("u1"));
    assert_eq!(caisses::exiger_sur(&mut base, Some("u1")).unwrap(), "c-awa");
    assert_eq!(caisses::exiger_sur(&mut base, Some("u2")).unwrap(), "c-awa");
    assert_eq!(caisses::exiger_sur(&mut base, None).unwrap(), "c-awa");

    // Revenir au tiroir unique reste permis, caisse ouverte ou non : le
    // comportement ne change pas, seul le reglage est remis a '0'.
    caisses::definir_par_utilisateur_sur(&mut base, false).unwrap();
    let v: String = base
        .lire_une("SELECT valeur FROM config_app WHERE cle = 'caisse_par_utilisateur'", &[], |r| r.get(0))
        .unwrap()
        .unwrap();
    assert_eq!(v, "0");
}

/// L'index est pose par `persistance/v2.rs`, donc sur une base en fichier
/// SQLite ; PostgreSQL ne l'a pas (D69, trouve et pas corrige).
#[test]
fn un_utilisateur_ne_peut_pas_ouvrir_deux_caisses() {
    let mut base = Base::ouvrir(":memory:").expect("base en mémoire");
    persistance::initialiser_tables(base.sqlite_mut().unwrap()).expect("schéma");
    creer_utilisateur(&mut base, "u1", "Awa", "employe");
    ouvrir_caisse(&mut base, "c-awa", Some("u1"));

    // Deux tiroirs ouverts au meme nom, c'est un fond de caisse compte
    // deux fois. L'index partiel (pose pour le mode nominatif, retire en
    // C.6 mais l'index reste) le refuse en base, pas seulement a
    // l'ecran.
    let deuxieme = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ouvrir_caisse(&mut base, "c-awa-2", Some("u1"));
    }));
    assert!(deuxieme.is_err());
}

/// La console ne se desactive pas elle-meme.
///
/// Elle apparait dans la liste des postes, comme le serveur. Si le
/// bouton « Desactiver » y avait le meme effet que sur une caisse, un
/// clic suffirait a fermer le seul ecran depuis lequel on aurait pu le
/// defaire : la connexion suivante recevrait « Ce poste a ete
/// desactive » et il n'y aurait plus de chemin de retour.
#[test]
fn un_poste_qui_n_est_pas_une_caisse_ne_se_desactive_pas() {
    let mut base = base();
    creer_utilisateur(&mut base, "u1", "Patron", "patron");

    for genre in ["console", "serveur"] {
        let poste = postes::inscrire_ou_retrouver_sur(&mut base, genre, genre, genre, None)
            .unwrap()
            .id;
        let refus = postes::desactiver_sur_base(&mut base, &poste, "patron");
        assert!(refus.is_err(), "un poste « {genre} » a ete desactive");

        let actif: i64 = base
            .lire_une(
                "SELECT actif FROM poste WHERE id = ?1", &parametres![poste], |r| r.get(0))
            .unwrap()
            .unwrap();
        assert_eq!(actif, 1, "le poste « {genre} » doit rester allume");
    }

    // La caisse, elle, se desactive toujours : la garde ne doit pas
    // avoir emporte le cas normal.
    let caisse = poste_test(&mut base, "Caisse 1");
    postes::desactiver_sur_base(&mut base, &caisse, "patron").unwrap();
}
