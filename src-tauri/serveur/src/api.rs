//! Les routes du serveur.

use std::net::TcpStream;
use std::sync::Arc;

use serde_json::{json, Value};

use gescom_noyau::portes::{verifier_permission_sur, ContexteUtilisateur};
use gescom_noyau::protocole::{
    CodeErreur, DemandeConnexion, DossierOuvrable, Identite, LotEvenements, Reponse, Sante,
};
use gescom_noyau::VERSION_PROTOCOLE;
use gescom_noyau::registre::{Appelant, ContexteBase};
use gescom_noyau::{caisses, parametres, persistance, postes, sessions};

use crate::etat::Serveur;
use crate::http::{repondre_html, repondre_json, repondre_texte, Requete};
use crate::journal_technique as journal;
use crate::sauvegarde;

/// Au-dela, une commande reussie laisse quand meme une ligne : c'est
/// par la qu'on voit une base qui rame avant que les caisses se
/// plaignent.
const COMMANDE_LENTE: std::time::Duration = std::time::Duration::from_secs(2);

pub fn traiter(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    // Le navigateur embarque envoie un OPTIONS avant tout POST porteur
    // d'un en-tete Authorization. Sans reponse, aucune commande ne part
    // — et rien n'apparait dans les journaux du serveur, ce qui rend le
    // diagnostic penible.
    if req.methode == "OPTIONS" {
        return repondre_texte(flux, 204, "");
    }
    // Le contexte des lignes du journal technique ecrites par ce fil.
    journal::contexte(format!("{} {} {}", req.ip, req.methode, req.chemin));

    match (req.methode.as_str(), req.chemin.as_str()) {
        // La console du serveur. Ce qu'elle montre sans mot de passe
        // est exactement ce que `/sante` expose deja : aucune donnee de
        // commerce.
        ("GET", "/") | ("GET", "/console") => {
            repondre_html(flux, &crate::console::page(srv.port))
        }
        ("GET", "/sante") => sante(srv, flux),
        ("POST", "/connexion") => connexion(srv, req, flux),
        ("POST", "/deconnexion") => deconnexion(srv, req, flux),
        ("POST", "/secours") => secours(srv, req, flux),
        ("POST", "/rpc") => rpc(srv, req, flux),
        ("GET", "/rpc/catalogue") => {
            repondre_json(flux, 200, &json!({ "commandes": srv.registre.noms() }))
        }
        ("GET", "/canal") => canal(srv, req, flux),
        ("POST", "/sauvegarde") => sauvegarde_manuelle(srv, req, flux),
        ("POST", "/entretien") => entretien(srv, req, flux),
        ("POST", "/journal-poste") => journal_poste(srv, req, flux),
        ("GET", "/journal") => lire_journal(srv, req, flux),
        ("GET", "/reseau") => lire_reseau(srv, req, flux),
        ("POST", "/reseau") => changer_reseau(srv, req, flux),
        _ => erreur(
            flux,
            404,
            CodeErreur::Technique,
            &format!("Route inconnue : {} {}", req.methode, req.chemin),
        ),
    }
}

// =====================================================================
//  Sante — la seule route ouverte sans jeton
// =====================================================================

/// Volontairement anonyme : c'est ce que le poste caisse interroge
/// AVANT d'avoir un jeton, pour dire « serveur joignable » plutot que
/// « identifiant incorrect » quand c'est le reseau qui manque. Elle ne
/// divulgue aucune donnee de commerce.
fn sante(srv: &Arc<Serveur>, flux: &mut TcpStream) -> std::io::Result<()> {
    // Le controle d'integrite est une PRAGMA SQLite : pas de pendant
    // PostgreSQL pour l'instant, donc pas de controle sur ce moteur.
    let base_saine = srv
        .base
        .lock()
        .ok()
        .map(|b| match b.sqlite() {
            Some(conn) => persistance::verifier_integrite(conn).map(|o| o.is_none()).unwrap_or(false),
            None => true,
        })
        .unwrap_or(false);
    // Les sessions, elles, sont portees (D11) : le compte est exact sur
    // les deux moteurs.
    let connectes = srv
        .base
        .lock()
        .ok()
        .map(|mut b| sessions::lister_actives_sur(&mut b).map(|v| v.len()).unwrap_or(0))
        .unwrap_or(0);
    // D43 : l'ecran de connexion d'une base neuve le dit. Rien du
    // commerce : seulement qu'il n'est pas encore cree.
    let assistant_a_faire = srv
        .base
        .lock()
        .ok()
        .map(|mut b| gescom_noyau::assistant::a_faire_sur(&mut *b))
        .unwrap_or(false);

    let s = Sante {
        version_protocole: VERSION_PROTOCOLE,
        version_serveur: env!("CARGO_PKG_VERSION").to_string(),
        demarre_le: srv.demarre_le.clone(),
        postes_connectes: connectes,
        base_saine,
        derniere_sauvegarde: srv.derniere_sauvegarde.lock().ok().and_then(|v| v.clone()),
        assistant_a_faire,
    };
    repondre_json(flux, 200, &serde_json::to_value(s).unwrap_or(Value::Null))
}

// =====================================================================
//  Connexion
// =====================================================================

fn connexion(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    let demande: DemandeConnexion = match req
        .json()
        .and_then(|v| serde_json::from_value(v).map_err(|e| format!("Demande illisible : {e}")))
    {
        Ok(d) => d,
        Err(m) => return erreur(flux, 400, CodeErreur::Technique, &m),
    };

    // Le refus doit etre net et immediat. Laisser passer une version
    // differente ferait lire des champs absents comme des zeros : des
    // montants faux, sans message d'erreur.
    if demande.version_protocole != VERSION_PROTOCOLE {
        return erreur(
            flux,
            426,
            CodeErreur::Technique,
            &format!(
                "Ce poste parle la version {} du protocole, le serveur la version {}. \
                 Mettre les deux à la même version de Gescom.",
                demande.version_protocole, VERSION_PROTOCOLE
            ),
        );
    }

    // D11 : l'authentification passe par `Base`, sur les deux moteurs —
    // sessions, postes et permissions sont portes. Seules les 186
    // commandes du registre restent sur `Connection` pour l'instant.
    let mut base = match srv.base.lock() {
        Ok(b) => b,
        Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
    };

    let ligne = base.lire_une(
        "SELECT ua.utilisateur_id, ua.mot_de_passe, ua.doit_changer_mdp,
                u.nom, r.nom
         FROM utilisateur_auth ua
         JOIN utilisateur u ON u.id = ua.utilisateur_id
         JOIN role r        ON r.id = u.role_id
         WHERE (ua.pseudo = ?1 OR ua.email = ?1) AND u.actif = 1",
        &gescom_noyau::parametres![demande.identifiant.clone()],
        |r| {
            Ok((
                r.get::<String>(0)?,
                r.get::<String>(1)?,
                r.get::<i64>(2)?,
                r.get::<String>(3)?,
                r.get::<String>(4)?,
            ))
        },
    );

    // Meme message pour « identifiant inconnu » et « mot de passe
    // faux » : distinguer les deux revient a confirmer qu'un compte
    // existe a qui essaie des noms au hasard.
    let Ok(Some((utilisateur_id, hash, doit_changer, nom, role))) = ligne else {
        return erreur(
            flux,
            401,
            CodeErreur::Authentification,
            "Identifiant ou mot de passe incorrect",
        );
    };
    if !bcrypt::verify(&demande.mot_de_passe, &hash).unwrap_or(false) {
        return erreur(
            flux,
            401,
            CodeErreur::Authentification,
            "Identifiant ou mot de passe incorrect",
        );
    }

    // La console du serveur n'est pas une caisse : elle n'encaisse
    // pas, et surtout elle ne doit pas pouvoir etre desactivee depuis
    // elle-meme.
    let genre = if demande.poste_empreinte == crate::console::EMPREINTE {
        "console"
    } else {
        "caisse"
    };
    let poste = match postes::inscrire_ou_retrouver_sur(
        &mut base,
        &demande.poste_nom,
        &demande.poste_empreinte,
        genre,
        Some(&req.ip),
    ) {
        Ok(p) => p,
        Err(e) => return erreur(flux, 500, CodeErreur::Technique, &e),
    };
    if !poste.actif {
        return erreur(
            flux,
            403,
            CodeErreur::Permission,
            "Ce poste a été désactivé depuis le serveur.",
        );
    }

    // v3 : le dossier de la session. Un seul dossier : il s'ouvre tout
    // seul (toutes les installations d'aujourd'hui). Plusieurs : celui
    // demande, sinon celui memorise pour cette personne, sinon la session
    // s'ouvre SANS dossier et l'ecran fait choisir.
    let dossiers = match gescom_noyau::dossiers::lire_dossiers_sur(&mut base) {
        Ok(l) => l,
        Err(e) => return erreur(flux, 500, CodeErreur::Technique, &e),
    };
    let ouverts: Vec<DossierOuvrable> = dossiers
        .iter()
        .filter(|d| d["clos"] == false)
        .map(|d| DossierOuvrable {
            id: d["id"].as_str().unwrap_or("").to_string(),
            code: d["code"].as_str().unwrap_or("").to_string(),
            societe: d["societe"].as_str().unwrap_or("").to_string(),
        })
        .collect();
    // v3, C-2 : seulement les dossiers ou cette personne entre.
    let permis = match gescom_noyau::acces_dossiers::dossiers_ouverts_a_sur(
        &mut base,
        &utilisateur_id,
        &ouverts.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
    ) {
        Ok(p) => p,
        Err(e) => return erreur(flux, 500, CodeErreur::Technique, &e),
    };
    let ouverts: Vec<DossierOuvrable> = ouverts.into_iter().filter(|d| permis.contains(&d.id)).collect();
    if ouverts.is_empty() {
        return erreur(
            flux,
            403,
            CodeErreur::Permission,
            "Aucun dossier ne vous est ouvert. Demander au patron.",
        );
    }
    let memorise = gescom_noyau::dossiers::dossier_memorise_sur(&mut base, &utilisateur_id)
        .ok()
        .flatten()
        .filter(|m| ouverts.iter().any(|d| &d.id == m));
    let dossier_choisi: Option<String> = match demande.dossier_id.as_deref().filter(|d| !d.is_empty()) {
        Some(d) => {
            if let Err(e) = gescom_noyau::dossiers::dossier_ouvert_sur(&mut base, d) {
                return erreur(flux, 409, CodeErreur::Technique, &e);
            }
            if !ouverts.iter().any(|o| o.id == d) {
                return erreur(flux, 403, CodeErreur::Permission, "Ce dossier ne vous est pas ouvert.");
            }
            Some(d.to_string())
        }
        None if ouverts.len() == 1 => Some(ouverts[0].id.clone()),
        None => memorise,
    };
    // D22 : plusieurs dossiers demandent le SERVEUR, pas PostgreSQL.
    // Tout passe par `Base` (D-2) : un dossier choisi est servi sur
    // SQLite comme sur PostgreSQL.
    if demande.memoriser_dossier == Some(true) {
        if let Some(d) = dossier_choisi.as_deref() {
            gescom_noyau::dossiers::memoriser_dossier_sur(&mut base, &utilisateur_id, Some(d)).ok();
        }
    }
    let dossier_societe = dossier_choisi
        .as_deref()
        .and_then(|d| ouverts.iter().find(|o| o.id == d).map(|o| o.societe.clone()));

    let (session_id, jeton, expire_le) = match sessions::ouvrir_dans_dossier_sur(
        &mut base,
        &poste.id,
        &utilisateur_id,
        dossier_choisi.as_deref(),
    ) {
        Ok(t) => t,
        Err(e) => return erreur(flux, 500, CodeErreur::Technique, &e),
    };

    let _ = base.executer(
        "UPDATE utilisateur_auth SET derniere_connexion = ?1 WHERE utilisateur_id = ?2",
        &gescom_noyau::parametres![gescom_noyau::utils::maintenant_iso(), utilisateur_id.clone()],
    );

    // Le role DANS le dossier ouvert (C-2) ; sans dossier encore, le
    // global — `choisir_dossier` rendra celui du dossier choisi.
    let role = match dossier_choisi.as_deref() {
        Some(d) => gescom_noyau::acces_dossiers::role_dans_sur(&mut base, &utilisateur_id, d)
            .ok()
            .flatten()
            .unwrap_or(role),
        None => role,
    };
    let mut permissions: Vec<String> =
        gescom_noyau::portes::permissions_de_sur(&mut base, &utilisateur_id, &role)
            .into_iter()
            .collect();
    permissions.sort();

    let identite = Identite {
        jeton: jeton.clone(),
        utilisateur_id,
        utilisateur_nom: nom,
        role,
        permissions,
        doit_changer_mdp: doit_changer != 0,
        poste_id: poste.id.clone(),
        expire_le,
        caisse_par_utilisateur: caisses::par_utilisateur_sur(&mut *base),
        dossier_id: dossier_choisi,
        dossier_societe,
        dossiers: ouverts,
    };
    drop(base);

    srv.enregistrer_jeton(jeton, session_id);
    srv.canal
        .publier("poste_connecte", "poste", Some(poste.id.clone()), &poste.id);

    repondre_json(
        flux,
        200,
        &serde_json::to_value(identite).unwrap_or(Value::Null),
    )
}

/// « Mot de passe oublié ? » (D73) : le code de secours du patron contre un
/// nouveau mot de passe. Sans jeton : c'est quand on ne peut plus entrer.
/// Le code, quatre-vingts bits, ne se devine pas ; un refus est le meme
/// quel que soit le motif. Il n'ouvre pas de session : on se connecte.
fn secours(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    let corps = match req.json() {
        Ok(v) => v,
        Err(m) => return erreur(flux, 400, CodeErreur::Technique, &m),
    };
    let champ = |nom: &str| corps.get(nom).and_then(Value::as_str).unwrap_or("").to_string();
    let mut base = match srv.base.lock() {
        Ok(b) => b,
        Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
    };
    // Aucun dossier n'est ouvert : le journal l'ecrit dans celui d'origine,
    // pas dans le dernier servi a quelqu'un d'autre.
    if let Err(e) = base.choisir_dossier(gescom_noyau::dossiers::DOSSIER_DEFAUT) {
        return erreur(flux, 500, CodeErreur::Technique, &e.0);
    }
    match gescom_noyau::secours::reprendre_avec_code_sur(
        &mut base,
        &champ("identifiant"),
        &champ("code"),
        &champ("nouveau_mot_de_passe"),
    ) {
        Ok(v) => {
            drop(base);
            repondre_json(flux, 200, &v)
        }
        Err(e) => erreur(flux, 401, CodeErreur::Authentification, &e),
    }
}

fn deconnexion(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    if let Some(jeton) = req.jeton() {
        if let Some(session_id) = srv.session_du_jeton(jeton) {
            if let Ok(mut base) = srv.base.lock() {
                sessions::revoquer_sur(&mut base, &session_id, "deconnexion").ok();
            }
        }
        srv.oublier_jeton(jeton);
    }
    repondre_json(flux, 200, &json!({ "etat": "ok" }))
}

// =====================================================================
//  Appel de commande
// =====================================================================

fn rpc(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    // D26 : ce qui s'ecrit pendant cette requete est signe par
    // l'utilisateur de la SESSION, pas par le premier compte de son role.
    let _auteur = gescom_noyau::auteur::poser(&appelant.utilisateur_id);

    let corps = match req.json() {
        Ok(v) => v,
        Err(m) => return erreur(flux, 400, CodeErreur::Technique, &m),
    };
    let nom = corps.get("commande").and_then(Value::as_str).unwrap_or("");
    let mut params = corps.get("params").cloned().unwrap_or(Value::Null);
    journal::contexte_ajouter(&format!(
        "{nom} · {}@{}",
        court(&appelant.utilisateur_id),
        court(&appelant.poste_id)
    ));
    let depart = std::time::Instant::now();

    let Some(entree) = srv.registre.trouver(nom) else {
        return erreur(
            flux,
            404,
            CodeErreur::CommandeInconnue,
            &format!(
                "Le serveur ne connaît pas la commande « {nom} ». \
                 Ce poste est probablement plus récent que le serveur.",
            ),
        );
    };

    // Les permissions se lisent en base a CHAQUE appel — via `Base`,
    // portee (D11) — et sur les DEUX moteurs : c'est ce qui rend un
    // retrait de droit immediat, comme la revocation d'une session. Les
    // garder en memoire ferait attendre le redemarrage du serveur.
    // Fait AVANT de savoir si la commande elle-meme peut s'executer :
    // une caisse sans le droit doit lire un refus de permission, pas
    // un refus generique « pas encore sur PostgreSQL ».
    if let Some(permission) = entree.permission {
        let ctx = ContexteUtilisateur {
            id: appelant.utilisateur_id.clone(),
            role: appelant.role.clone(),
        };
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if let Err(e) = verifier_permission_sur(&mut base, &ctx, permission) {
            return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
        }
    }

    // v3 : une session sans dossier ne fait qu'une chose — le choisir.
    if appelant.dossier_id.is_empty() && nom != "choisir_dossier" && nom != "lire_dossiers" {
        return erreur(
            flux,
            409,
            CodeErreur::DossierAChoisir,
            "Choisir un dossier avant de continuer.",
        );
    }

    // D43 : une base neuve ne sert que l'assistant du patron. Lu en base
    // a chaque appel, comme les permissions : l'assistant fini, tous les
    // postes travaillent sans redemarrer le serveur.
    {
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if let Some(refus) = gescom_noyau::assistant::refus_si_a_faire(&mut *base, nom) {
            return erreur(flux, 409, CodeErreur::Metier, &refus);
        }
        // D73 : un mot de passe provisoire se change avant d'ecrire.
        if let Some(refus) =
            gescom_noyau::secours::refus_si_provisoire(&mut base, &appelant.utilisateur_id, nom, entree.ecrit)
        {
            return erreur(flux, 409, CodeErreur::Metier, &refus);
        }
    }

    // v3, C-1 : les permissions de LECTURE (`coeur::lecture`). Refuser
    // avant d'appeler, neutraliser les parametres qui trahiraient, puis
    // masquer la reponse. Lu en base a chaque appel, comme le reste.
    let lectures = if gescom_noyau::coeur::lecture::regles(nom).is_empty() {
        None
    } else {
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if !appelant.dossier_id.is_empty() {
            let _ = base.choisir_dossier(&appelant.dossier_id);
        }
        let perms = gescom_noyau::portes::permissions_de_sur(&mut base, &appelant.utilisateur_id, &appelant.role);
        let a = |p: &str| perms.contains(p);
        if let Some(manque) = gescom_noyau::coeur::lecture::refus(nom, a) {
            let e = gescom_noyau::portes::ErreurPermission::Refuse {
                role: appelant.role.clone(),
                permission: manque.to_string(),
            };
            return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
        }
        if gescom_noyau::coeur::lecture::session_caisse_a_verifier(nom, a) {
            let session = params
                .get("sessionId")
                .or_else(|| params.get("session_id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let a_moi = gescom_noyau::caisse::session_ouverte_par_sur(&mut base, &session)
                .ok()
                .flatten()
                .is_some_and(|u| u == appelant.utilisateur_id);
            if !a_moi {
                let e = gescom_noyau::portes::ErreurPermission::Refuse {
                    role: appelant.role.clone(),
                    permission: gescom_noyau::coeur::lecture::CAISSE_LIRE_AUTRES.to_string(),
                };
                return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
            }
        }
        gescom_noyau::coeur::lecture::neutraliser(nom, a, &mut params);
        Some(perms)
    };

    // D22 (v3, D-2) : le serveur sert TOUT par `Base`, sur les deux
    // moteurs. Le chemin `Connection` (D11) est parti : sur SQLite comme
    // sur PostgreSQL, une seule facon d'executer une commande, celle que
    // les scenarios `*_base.rs` eprouvent. `socle::tests_d2` garantit
    // que chaque commande a sa version `Base`.
    let poignee_base = entree.poignee_base;
    let resultat = {
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        // La `Base` est partagee entre toutes les sessions : on la place
        // sur le dossier de CELLE-CI avant chaque commande. C'est ce qui
        // fait qu'une vente tombe dans la bonne societe.
        if !appelant.dossier_id.is_empty() {
            if let Err(e) = base.choisir_dossier(&appelant.dossier_id) {
                return erreur(flux, 500, CodeErreur::Technique, &e.0);
            }
        }
        // D72 : ce que Gescom simplifie n'a pas. APRES le choix du dossier :
        // l'edition est la sienne, pas celle de la session d'avant.
        if let Some(refus) = gescom_noyau::edition::refus_sur(&mut *base, nom) {
            return erreur(flux, 409, CodeErreur::Metier, &refus);
        }
        // Lot C.5 : une horloge qui recule (pile du BIOS, coupure). Si
        // l'heure de cette machine est en arriere de plus de cinq minutes
        // sur la derniere ecriture reussie, AUCUNE ecriture ne passe —
        // la vente tomberait au mauvais jour. Les lectures continuent.
        // Seul le geste du patron qui leve la garde y echappe.
        let horloge_gardee = entree.ecrit && !gescom_noyau::coeur::horloge::exemptee(nom);
        if horloge_gardee {
            let maintenant = gescom_noyau::utils::maintenant_iso();
            if let Err(m) = gescom_noyau::horloge::verifier_sur(&mut *base, &maintenant) {
                return erreur(flux, 409, CodeErreur::Metier, &m);
            }
        }
        // v3, D-4 (D21) : une ecriture datee tombe dans un exercice
        // ouvert du dossier, ou elle ne s'ecrit pas. Juge ici, une fois,
        // plutot que dans chacune des trente commandes qui datent.
        if let Some(cles) = gescom_noyau::dossiers::date_d_ecriture(nom) {
            let date = cles
                .iter()
                .find_map(|c| params.get(*c).and_then(Value::as_str))
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(str::to_string)
                .unwrap_or_else(gescom_noyau::utils::maintenant_iso);
            if let Err(m) = gescom_noyau::dossiers::verifier_date_sur(&mut base, &date) {
                return erreur(flux, 409, CodeErreur::Metier, &m);
            }
        }
        let resultat = poignee_base(
            &mut ContexteBase {
                base: &mut base,
                appelant: &appelant,
            },
            params,
        );
        // C.5 : la reference avance avec chaque ecriture reussie (jamais
        // en arriere, `coeur::horloge::nouvelle_reference`). Une erreur
        // ici ne defait pas l'ecriture, deja validee : elle se note au
        // journal technique, la garde jugera sur l'ancienne reference.
        if entree.ecrit && resultat.is_ok() {
            let maintenant = gescom_noyau::utils::maintenant_iso();
            if let Err(e) = gescom_noyau::horloge::noter_ecriture_sur(&mut *base, &maintenant) {
                journal::avertissement(format!("horloge : derniere ecriture non notee : {e}"));
            }
        }
        resultat
    };

    let resultat = match &lectures {
        Some(perms) => resultat.map(|mut v| {
            gescom_noyau::coeur::lecture::filtrer(nom, |p| perms.contains(p), &appelant.utilisateur_id, &mut v);
            v
        }),
        None => resultat,
    };

    // L'evenement n'est publie que si la commande a REUSSI. Prevenir
    // les autres postes d'une vente refusee les ferait recharger pour
    // rien, et pire, laisserait croire que quelque chose a bouge.
    if entree.ecrit && resultat.is_ok() {
        srv.canal.publier(nom, "commande", None, &appelant.poste_id);
    }

    let reponse = Reponse::depuis(resultat);
    let code = match &reponse {
        Reponse::Ok { .. } => 200,
        Reponse::Erreur { .. } => 409,
    };
    let duree = depart.elapsed();
    match &reponse {
        // Un refus metier est normal (stock insuffisant, caisse fermee) ;
        // il se lit quand meme : « pourquoi la caisse a dit non a 11 h ».
        Reponse::Erreur { message, .. } => journal::refus(format!("409 · {message}")),
        Reponse::Ok { .. } if duree > COMMANDE_LENTE => {
            journal::avertissement(format!("commande lente : {} ms", duree.as_millis()))
        }
        Reponse::Ok { .. } => {}
    }
    repondre_json(
        flux,
        code,
        &serde_json::to_value(reponse).unwrap_or(Value::Null),
    )
}

fn authentifier(srv: &Arc<Serveur>, req: &Requete) -> Result<Appelant, (CodeErreur, String)> {
    let jeton = req.jeton().ok_or((
        CodeErreur::Authentification,
        "Jeton absent — se connecter au serveur.".to_string(),
    ))?;
    let session_id = srv.session_du_jeton(jeton).ok_or((
        CodeErreur::Authentification,
        "Session inconnue du serveur — se reconnecter.".to_string(),
    ))?;

    let mut base = srv
        .base
        .lock()
        .map_err(|_| (CodeErreur::Technique, "Base indisponible.".to_string()))?;

    match sessions::etat_sur(&mut base, &session_id) {
        sessions::Etat::Valide {
            utilisateur_id,
            role,
            poste_id,
            dossier_id,
        } => {
            // La commande de `/rpc`, pour l'ecran des sessions (C-4) :
            // lue sans echouer — un corps illisible sera refuse plus
            // loin, avec le bon message.
            // Un struct a un seul champ : serde saute le reste sans le
            // construire (une image de 10 Mo ne se lit pas deux fois).
            #[derive(serde::Deserialize)]
            struct Tete {
                commande: Option<String>,
            }
            let commande = if req.chemin == "/rpc" {
                serde_json::from_slice::<Tete>(&req.corps).ok().and_then(|t| t.commande)
            } else {
                None
            };
            sessions::toucher_sur(&mut base, &session_id, commande.as_deref());
            Ok(Appelant {
                utilisateur_id,
                role,
                poste_id,
                // Vide = pas encore choisi (plusieurs dossiers, aucun
                // memorise) : seul `choisir_dossier` passe.
                dossier_id: dossier_id.unwrap_or_default(),
                session_id: session_id.clone(),
            })
        }
        sessions::Etat::Expiree => Err((
            CodeErreur::Authentification,
            "Session expirée — se reconnecter.".to_string(),
        )),
        sessions::Etat::Revoquee => Err((
            CodeErreur::Authentification,
            "Session fermée depuis le serveur.".to_string(),
        )),
        sessions::Etat::PosteFerme => Err((
            CodeErreur::Authentification,
            "Ce poste a été désactivé depuis le serveur.".to_string(),
        )),
        sessions::Etat::Inconnue => Err((
            CodeErreur::Authentification,
            "Session inconnue — se reconnecter.".to_string(),
        )),
    }
}

// =====================================================================
//  Canal
// =====================================================================

fn canal(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    let depuis: u64 = req
        .parametres
        .get("depuis")
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| srv.canal.seq_courant());

    // La longue attente se fait SANS le verrou de la base : le tenir
    // trente secondes bloquerait toutes les caisses.
    let (evenements, seq_max) = srv.canal.depuis(depuis, &appelant.poste_id);
    let lot = LotEvenements {
        evenements,
        seq_max,
    };
    repondre_json(flux, 200, &serde_json::to_value(lot).unwrap_or(Value::Null))
}

// =====================================================================
//  Sauvegarde
// =====================================================================

fn sauvegarde_manuelle(
    srv: &Arc<Serveur>,
    req: &Requete,
    flux: &mut TcpStream,
) -> std::io::Result<()> {
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    let _auteur = gescom_noyau::auteur::poser(&appelant.utilisateur_id);
    let ctx = ContexteUtilisateur {
        id: appelant.utilisateur_id,
        role: appelant.role,
    };
    // Le verrou se prend et se relache tout de suite : `sauvegarde` le
    // reprendra pour son propre compte, et le garder ici bloquerait les
    // caisses pendant toute la copie. Le controle passe par `Base`
    // (portee), sur les deux moteurs — un refus de permission doit
    // rester un refus de permission, meme la ou la sauvegarde
    // elle-meme n'est pas encore possible (D4).
    {
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if let Err(e) = verifier_permission_sur(&mut base, &ctx, "sauvegarde:lancer") {
            return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
        }
    }

    match sauvegarde::maintenant(srv) {
        Ok(chemin) => repondre_json(flux, 200, &json!({ "etat": "ok", "fichier": chemin })),
        Err(e) => erreur(flux, 500, CodeErreur::Technique, &e),
    }
}

// =====================================================================
//  Entretien — le travail du serveur (D9)
// =====================================================================

fn entretien(
    srv: &Arc<Serveur>,
    req: &Requete,
    flux: &mut TcpStream,
) -> std::io::Result<()> {
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    let _auteur = gescom_noyau::auteur::poser(&appelant.utilisateur_id);
    let ctx = ContexteUtilisateur {
        id: appelant.utilisateur_id,
        role: appelant.role,
    };

    // Meme permission que la sauvegarde : entretenir et sauvegarder
    // vont ensemble, dans la console du serveur. Ici le verrou de la
    // base se GARDE pendant toute l'operation — le travail porte sur la
    // base elle-meme (reimputation, reindexation, compactage) — et les
    // caisses patientent : c'est pour cela que la console conseille de
    // le faire hors ouverture.
    //
    // Le dossier des copies se calcule AVANT le verrou : `dossier`
    // relit le reglage par `Base` et reprend donc le verrou lui-meme.
    // Le calculer apres, verrou en main, enverrait le serveur se
    // mordre la main (interblocage sur le mutex de la base).
    let dossier_copies = sauvegarde::dossier(srv);
    let mut base = match srv.base.lock() {
        Ok(b) => b,
        Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
    };
    if let Err(e) = verifier_permission_sur(&mut base, &ctx, "sauvegarde:lancer") {
        return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
    }

    match parametres::entretenir_base_sur_base(&mut base, &dossier_copies) {
        Ok(mut v) => {
            v["etat"] = json!("ok");
            repondre_json(flux, 200, &v)
        }
        Err(e) => erreur(flux, 500, CodeErreur::Technique, &e),
    }
}

// =====================================================================
//  Journal des postes — les erreurs des caisses (v3, B-2)
// =====================================================================

fn journal_poste(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    use crate::journal_poste::{self as jp, Verdict};
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    if req.corps.len() > jp::TAILLE_MAX {
        return erreur(flux, 413, CodeErreur::Technique, "Signalement trop long (4 Ko au plus).");
    }
    // Le poste en boucle d'erreur : on jette. Une ligne le dit, une fois
    // par minute ; le reste ne laisse aucune trace (c'est le but).
    let verdict = srv
        .limiteur_postes
        .lock()
        .map(|mut l| l.juger(&appelant.poste_id, std::time::Instant::now()))
        .unwrap_or(Verdict::Refuse);
    let nom = srv
        .base
        .lock()
        .ok()
        .and_then(|mut b| postes::lire_sur(&mut b, &appelant.poste_id).ok())
        .map(|p| p.nom)
        .unwrap_or_else(|| court(&appelant.poste_id).to_string());
    match verdict {
        Verdict::Accepte => {}
        Verdict::PremierRefus => {
            journal::avertissement(format!(
                "{nom} envoie plus de {} erreurs par minute : les suivantes sont jetées.",
                jp::PAR_MINUTE
            ));
            return repondre_json(flux, 429, &json!({ "etat": "jete" }));
        }
        Verdict::Refuse => return repondre_json(flux, 429, &json!({ "etat": "jete" })),
    }
    let signalement: jp::Signalement = match req.json().and_then(|v| {
        serde_json::from_value(v).map_err(|e| format!("Signalement illisible : {e}"))
    }) {
        Ok(s) => s,
        Err(m) => return erreur(flux, 400, CodeErreur::Technique, &m),
    };
    journal::poste(jp::ligne(&nom, &signalement));
    repondre_json(flux, 200, &json!({ "etat": "ok" }))
}

// =====================================================================
//  Journal technique — lu depuis la console (v3, B-3)
// =====================================================================

/// Les dernieres lignes du journal technique. Meme permission que la
/// sauvegarde : c'est la console du serveur qui la lit, pas la fenetre
/// d'une caisse.
fn lire_journal(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    let ctx = ContexteUtilisateur { id: appelant.utilisateur_id, role: appelant.role };
    {
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if let Err(e) = verifier_permission_sur(&mut base, &ctx, "sauvegarde:lancer") {
            return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
        }
    }
    let niveau = req.parametres.get("niveau").map(String::as_str).filter(|n| !n.is_empty() && *n != "tout");
    let n = req
        .parametres
        .get("n")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 1000);
    match journal::dernieres_lignes(n, niveau) {
        Ok(lignes) => repondre_json(
            flux,
            200,
            &json!({
                "fichier": journal::chemin().map(|c| c.display().to_string()),
                "niveaux": journal::NIVEAUX,
                "lignes": lignes,
            }),
        ),
        Err(m) => erreur(flux, 400, CodeErreur::Technique, &m),
    }
}

// =====================================================================
//  Reseau du serveur — le panneau de la console (27/10/2026)
// =====================================================================

/// La permission qui change le port et l'ecoute (reservee a qui voit
/// tous les dossiers, `portes::PERMISSIONS_DE_TOUTE_LA_BASE`).
const PERMISSION_RESEAU: &str = "parametres:modifier";

/// Les postes connectes, hors celui qui demande (la console elle-meme) :
/// ceux qui perdront le serveur s'il change de port.
fn autres_postes_connectes(srv: &Arc<Serveur>, poste_id: &str) -> usize {
    let Ok(mut base) = srv.base.lock() else { return 0 };
    let mut postes: Vec<String> = sessions::lister_actives_sur(&mut base)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.poste_id)
        .filter(|p| p != poste_id)
        .collect();
    postes.sort();
    postes.dedup();
    postes.len()
}

/// Ce que le panneau Reseau montre : le nom du poste, ses adresses, le
/// port et l'ecoute, ce qu'on tape sur les caisses, le pare-feu, la
/// recherche automatique — et si l'on peut changer, sinon pourquoi.
/// Lisible par toute session : rien de la boutique la-dedans.
fn lire_reseau(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    use gescom_noyau::coeur::reseau_serveur as regle;
    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    let a_la_permission = {
        let ctx = ContexteUtilisateur { id: appelant.utilisateur_id.clone(), role: appelant.role.clone() };
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        verifier_permission_sur(&mut base, &ctx, PERMISSION_RESEAU).is_ok()
    };
    let connectes = autres_postes_connectes(srv, &appelant.poste_id);

    // Sans le verrou de la base : `netsh` et la liste des cartes prennent
    // quelques dizaines de millisecondes.
    let poste = crate::reseau_local::nom_poste();
    let cartes = crate::reseau_local::cartes();
    let ips: Vec<String> = cartes.iter().map(|c| c.ip.to_string()).collect();
    let principale = cartes.iter().find(|c| c.principale);
    let ce_poste_seulement = srv.hote.trim().parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let a_saisir = if ce_poste_seulement {
        Vec::new()
    } else {
        match srv.hote.trim().parse::<std::net::Ipv4Addr>() {
            // Une ecoute reglee a la main sur UNE adresse : seulement elle.
            Ok(ip) if !ip.is_unspecified() => regle::adresses_a_saisir(&poste, &[ip.to_string()], srv.port),
            _ => regle::adresses_a_saisir(&poste, &ips, srv.port),
        }
    };
    let depuis_ce_poste = regle::requete_locale(&req.ip);
    let pourquoi_pas = regle::pourquoi_pas(depuis_ce_poste, !srv.reseau_modifiable, a_la_permission)
        .or_else(|| crate::configuration::ecriture_permise().err());
    let decouverte = srv.decouverte.lock().map(|d| d.clone()).unwrap_or_else(|_| Err("inconnu".to_string()));
    let port_udp = *decouverte.as_ref().unwrap_or(&gescom_noyau::decouverte::PORT);

    repondre_json(
        flux,
        200,
        &json!({
            "poste": poste,
            "cartes": cartes.iter().map(|c| json!({
                "ip": c.ip.to_string(),
                "carte": c.carte,
                "dhcp": c.dhcp,
                "principale": c.principale,
            })).collect::<Vec<_>>(),
            "port": srv.port,
            "ecoute": srv.hote,
            "ecoute_libelle": regle::libelle_ecoute(&srv.hote),
            "a_saisir": a_saisir,
            "avertissement_dhcp": principale.and_then(|c| regle::avertissement_dhcp(Some(&c.ip.to_string()), c.dhcp, &poste)),
            "parefeu": {
                "tcp": crate::reseau_local::regle_parefeu_presente(srv.port),
                "udp": crate::reseau_local::regle_recherche_presente(port_udp),
            },
            "decouverte": {
                "active": decouverte.is_ok(),
                "port": port_udp,
                "raison": decouverte.err(),
            },
            "postes_connectes": connectes,
            "en_service": srv.en_service,
            "depuis_ce_poste": depuis_ce_poste,
            "modifiable": pourquoi_pas.is_none(),
            "pourquoi_pas": pourquoi_pas,
            "configuration": crate::configuration::chemin().map(|c| c.display().to_string()),
            "plage": [gescom_noyau::protocole::PORT_DEFAUT, gescom_noyau::protocole::PORT_MAX],
        }),
    )
}

/// Change le port ou l'ecoute : `{"port": 40005, "ecoute": "0.0.0.0"}`.
///
/// Le serveur applique lui-meme : il reecrit `serveur.json` (le reste du
/// fichier garde), ecrit le geste a l'Historique — les deux, ou aucun —,
/// repond, puis redemarre sur le nouveau reglage (`main::tourner`). Les
/// caisses le perdent : elles le retrouvent par « Rechercher le serveur ».
fn changer_reseau(srv: &Arc<Serveur>, req: &Requete, flux: &mut TcpStream) -> std::io::Result<()> {
    use gescom_noyau::coeur::reseau_serveur::{self as regle, Refus, Reglage};
    use std::sync::atomic::Ordering;

    let appelant = match authentifier(srv, req) {
        Ok(a) => a,
        Err((code, message)) => return erreur(flux, 401, code, &message),
    };
    // D26 : la ligne de l'Historique est signee par la session.
    let _auteur = gescom_noyau::auteur::poser(&appelant.utilisateur_id);
    journal::contexte_ajouter(&format!("reseau · {}@{}", court(&appelant.utilisateur_id), court(&appelant.poste_id)));
    {
        let ctx = ContexteUtilisateur { id: appelant.utilisateur_id.clone(), role: appelant.role.clone() };
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if let Err(e) = verifier_permission_sur(&mut base, &ctx, PERMISSION_RESEAU) {
            return erreur(flux, 403, CodeErreur::Permission, &e.to_string());
        }
    }
    // Un changement a la fois, et pas pendant un redemarrage.
    let _un_a_la_fois = srv.changement_reseau.lock().unwrap_or_else(|e| e.into_inner());
    if srv.redemarrage.load(Ordering::SeqCst) {
        return erreur(flux, 409, CodeErreur::Metier, "Le serveur redémarre déjà sur un nouveau réglage.");
    }

    #[derive(serde::Deserialize)]
    struct Demande {
        port: i64,
        #[serde(default)]
        ecoute: Option<String>,
    }
    let demande: Demande = match req
        .json()
        .and_then(|v| serde_json::from_value(v).map_err(|e| format!("Demande illisible : {e}")))
    {
        Ok(d) => d,
        Err(m) => return erreur(flux, 400, CodeErreur::Technique, &m),
    };
    let actuel = Reglage { port: srv.port, ecoute: srv.hote.clone() };
    let Ok(port) = u16::try_from(demande.port) else {
        return erreur(flux, 409, CodeErreur::Metier, &Refus::PortHorsPlage(demande.port).message());
    };
    let voulu = Reglage { port, ecoute: demande.ecoute.unwrap_or_else(|| actuel.ecoute.clone()) };
    let nouveau = match regle::juger(&actuel, &voulu, regle::requete_locale(&req.ip), !srv.reseau_modifiable) {
        Ok(n) => n,
        Err(Refus::PasDuPosteServeur) => {
            return erreur(flux, 403, CodeErreur::Permission, &Refus::PasDuPosteServeur.message())
        }
        Err(r) => return erreur(flux, 409, CodeErreur::Metier, &r.message()),
    };
    if appelant.dossier_id.is_empty() {
        return erreur(flux, 409, CodeErreur::DossierAChoisir, "Choisir un dossier avant de continuer.");
    }
    let chemin = match crate::configuration::ecriture_permise() {
        Ok(c) => c,
        Err(m) => return erreur(flux, 409, CodeErreur::Metier, &m),
    };
    // Un port deja tenu par un autre programme : le serveur ne pourrait
    // pas y redemarrer, et plus aucune caisse ne le joindrait. On essaie
    // de l'ouvrir AVANT de rien ecrire.
    if nouveau.port != actuel.port {
        if let Err(e) = std::net::TcpListener::bind((nouveau.ecoute.as_str(), nouveau.port)) {
            return erreur(
                flux,
                409,
                CodeErreur::Metier,
                &format!(
                    "Le port {} est déjà pris sur ce poste ({e}) : un autre programme l'écoute. \
                     Choisir un autre port de la plage.",
                    nouveau.port
                ),
            );
        }
    }
    let existant = match crate::configuration::lire(&chemin) {
        Ok(t) => t,
        Err(m) => return erreur(flux, 409, CodeErreur::Metier, &m),
    };
    let contenu = match regle::fusionner_configuration(existant.as_deref(), &nouveau) {
        Ok(c) => c,
        Err(m) => return erreur(flux, 409, CodeErreur::Metier, &m),
    };

    // L'Historique et le fichier, tout ou rien : la ligne s'ecrit dans une
    // transaction validee APRES le fichier ; un fichier qui ne s'ecrit pas
    // defait la ligne, une validation qui echoue remet l'ancien fichier.
    {
        let mut base = match srv.base.lock() {
            Ok(b) => b,
            Err(_) => return erreur(flux, 500, CodeErreur::Technique, "Base indisponible."),
        };
        if let Err(e) = base.choisir_dossier(&appelant.dossier_id) {
            return erreur(flux, 500, CodeErreur::Technique, &e.0);
        }
        let auteur = gescom_noyau::argent::id_utilisateur_courant_sur(&mut *base);
        let maintenant = gescom_noyau::utils::maintenant_iso();
        let mut tx = match base.transaction() {
            Ok(t) => t,
            Err(e) => return erreur(flux, 500, CodeErreur::Technique, &e.0),
        };
        if let Err(m) = gescom_noyau::reseau_serveur::noter_changement_sur(&mut tx, &auteur, &actuel, &nouveau, &maintenant) {
            return erreur(flux, 500, CodeErreur::Technique, &m);
        }
        if let Err(m) = crate::configuration::ecrire(&chemin, &contenu) {
            // `tx` tombe sans etre validee : la ligne disparait avec elle.
            return erreur(flux, 500, CodeErreur::Technique, &m);
        }
        if let Err(e) = tx.valider() {
            let remis = match &existant {
                Some(t) => crate::configuration::ecrire(&chemin, t),
                None => std::fs::remove_file(&chemin).map_err(|e| e.to_string()),
            };
            let suite = match remis {
                Ok(()) => "serveur.json est remis comme avant".to_string(),
                Err(r) => format!("serveur.json n'a pas pu être remis comme avant ({r}) : le vérifier"),
            };
            return erreur(flux, 500, CodeErreur::Technique, &format!("Historique : {} — {suite}.", e.0));
        }
    }

    journal::info(format!(
        "Réseau du serveur changé : {} → {} ({}). Le serveur redémarre.",
        actuel.en_texte(),
        nouveau.en_texte(),
        chemin.display()
    ));
    let hote_console = if nouveau.ecoute == regle::ECOUTE_TOUTES { "127.0.0.1".to_string() } else { nouveau.ecoute.clone() };
    repondre_json(
        flux,
        200,
        &json!({
            "etat": "ok",
            "port": nouveau.port,
            "ecoute": nouveau.ecoute,
            "redemarrage": if srv.en_service { "service" } else { "relance" },
            // Ce que la console attend avant de se rouvrir : le service
            // revient en 5 s, ou 30 s, ou 60 s (sc failure, D12).
            "attente_max_s": if srv.en_service { 120 } else { 45 },
            "console": format!("http://{hote_console}:{}/console", nouveau.port),
        }),
    )?;
    // La reponse est partie ; la boucle s'arrete au prochain tour.
    let _ = flux.shutdown(std::net::Shutdown::Write);
    srv.redemarrage.store(true, Ordering::SeqCst);
    Ok(())
}

/// Les huit premiers caracteres d'un identifiant : assez pour retrouver
/// la ligne, pas de quoi encombrer le journal.
fn court(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// Repond une erreur ET la journalise : un 5xx est une erreur, le reste
/// un refus (jeton, permission, commande inconnue, mauvaise requete).
/// Le message seulement — jamais le corps de la requete (D10).
fn erreur(
    flux: &mut TcpStream,
    code_http: u16,
    code: CodeErreur,
    message: &str,
) -> std::io::Result<()> {
    if code_http >= 500 {
        journal::erreur(format!("{code_http} · {message}"));
    } else {
        journal::refus(format!("{code_http} · {message}"));
    }
    let r = Reponse::erreur(code, message);
    repondre_json(
        flux,
        code_http,
        &serde_json::to_value(r).unwrap_or(Value::Null),
    )
}
