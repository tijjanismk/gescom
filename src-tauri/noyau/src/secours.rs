//! Un mot de passe oublie (D73).
//!
//! - Un vendeur : qui gere les comptes lui remet un mot de passe
//!   provisoire, change a la connexion.
//! - Le patron : son CODE DE SECOURS, sur papier. Il ne sert qu'une fois ;
//!   un nouveau code le remplace dans le meme geste.
//! - Plus de code : `gescom-serveur --mot-de-passe IDENTIFIANT`, devant la
//!   machine, jamais par HTTP (comme `--promouvoir`, D6).
//!
//! Pas de bouton sans code : dans une boutique a un seul ordinateur, le
//! vendeur est devant le meme ecran que le patron.
//!
//! Le code vit dans `config_app` (`secours:<utilisateur>`), hache comme un
//! mot de passe ; il ne se relit jamais. Un code neuf est EN ATTENTE
//! jusqu'a ce que la personne dise l'avoir ecrit ; d'ici la, l'ancien papier
//! vaut encore. Le courant coupe au mauvais moment ne laisse personne sans
//! rien, et l'ecran sait qu'il manque un papier.
//!
//! Remettre un mot de passe ferme les sessions de la personne ; chaque geste
//! s'ecrit au journal.

use crate::base::{Acces, Base};
use crate::coeur::assistant::verifier_mot_de_passe;
use crate::coeur::secours as regle;
use crate::parametres;
use crate::utils::maintenant_iso;

/// Le meme message pour un identifiant inconnu, un compte sans code et un
/// code faux : les distinguer dirait qui a un code.
const REFUS: &str = "Identifiant ou code de secours incorrect";

fn cle(utilisateur_id: &str) -> String {
    format!("secours:{utilisateur_id}")
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Code {
    empreinte: String,
    cree_le: String,
}

/// Ce qui est range pour une personne. `ecrit` : le code qu'elle a dit
/// avoir recopie. `attente` : le dernier donne, pas encore confirme.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Codes {
    ecrit: Option<Code>,
    attente: Option<Code>,
}

fn lire_range(acces: &mut impl Acces, utilisateur_id: &str) -> Result<Codes, String> {
    let brut = acces
        .lire_une("SELECT valeur FROM config_app WHERE cle = ?1", &parametres![cle(utilisateur_id)], |r| r.get::<String>(0))
        .map_err(|e| e.0)?;
    Ok(brut.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default())
}

fn ranger(acces: &mut impl Acces, utilisateur_id: &str, codes: &Codes) -> Result<(), String> {
    let valeur = serde_json::to_string(codes).map_err(|e| e.to_string())?;
    acces
        .executer(
            "INSERT INTO config_app (cle, valeur) VALUES (?1, ?2)
             ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
            &parametres![cle(utilisateur_id), valeur],
        )
        .map_err(|e| e.0)?;
    Ok(())
}

fn journaliser(
    acces: &mut impl Acces,
    evenement: &str,
    cible: &Compte,
    par: &str,
    origine: &str,
    maintenant: &str,
) -> Result<(), String> {
    let dossier = acces.dossier().to_string();
    acces
        .executer(
            "INSERT INTO journal
               (id, type_evenement, entite_type, entite_id, auteur_id,
                nouveau_valeur, origine, date_evenement, dossier_id)
             VALUES (?1, ?2, 'utilisateur', ?3, ?4, ?5, ?6, ?7, ?8)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                evenement,
                cible.id.clone(),
                par,
                serde_json::json!({ "nom": cible.nom }).to_string(),
                origine,
                maintenant,
                dossier
            ],
        )
        .map_err(|e| e.0)?;
    Ok(())
}

/// Un compte, tel que ces gestes le jugent.
struct Compte {
    id: String,
    nom: String,
    pseudo: String,
    mot_de_passe: String,
    actif: bool,
    /// Tous les droits, partout : le role global les donne et aucun dossier
    /// ne le limite (C-2). C'est le patron ; lui seul a un code.
    patron: bool,
    /// Tous les droits, au moins dans UN dossier : prendre ce compte, c'est
    /// deja passer patron quelque part.
    tout_quelque_part: bool,
    protege: bool,
}

/// `par` : `ua.utilisateur_id = ?1`, ou l'identifiant de connexion.
fn lire_compte(acces: &mut impl Acces, par: &str, valeur: &str) -> Result<Option<Compte>, String> {
    acces
        .lire_une(
            &format!(
                "SELECT u.id, u.nom, ua.pseudo, ua.mot_de_passe, u.actif, COALESCE(r.acces_total, 0),
                        COALESCE(r.protege, 0), r.nom,
                        (SELECT COUNT(*) FROM utilisateur_dossier d WHERE d.utilisateur_id = u.id),
                        (SELECT COUNT(*) FROM utilisateur_dossier d JOIN role rd ON rd.id = d.role_id
                         WHERE d.utilisateur_id = u.id AND rd.acces_total = 1)
                 FROM utilisateur u
                 JOIN utilisateur_auth ua ON ua.utilisateur_id = u.id
                 JOIN role r ON r.id = u.role_id
                 WHERE {par}
                 ORDER BY u.actif DESC, CASE WHEN ua.pseudo = ?1 THEN 0 ELSE 1 END, u.id"
            ),
            &parametres![valeur],
            |r| {
                let superadmin = r.get::<String>(7)? == crate::portes::SUPERADMIN;
                let total = r.get::<i64>(5)? != 0;
                Ok(Compte {
                    id: r.get(0)?,
                    nom: r.get(1)?,
                    pseudo: r.get(2)?,
                    mot_de_passe: r.get(3)?,
                    actif: r.get::<i64>(4)? != 0,
                    patron: superadmin || (total && r.get::<i64>(8)? == 0),
                    tout_quelque_part: superadmin || total || r.get::<i64>(9)? != 0,
                    protege: superadmin || r.get::<i64>(6)? != 0,
                })
            },
        )
        .map_err(|e| e.0)
}

const PAR_ID: &str = "u.id = ?1";
/// Comme la connexion : le pseudo ou l'email, tels que tapes.
const PAR_IDENTIFIANT: &str = "(ua.pseudo = ?1 OR ua.email = ?1)";

/// Le code de la personne connectee : en a-t-elle un, depuis quand. Le code
/// lui-meme n'est nulle part.
pub fn lire_code_sur(base: &mut Base, utilisateur_id: &str) -> Result<serde_json::Value, String> {
    let c = lire_compte(base, PAR_ID, utilisateur_id)?.ok_or_else(|| "Compte introuvable.".to_string())?;
    let range = lire_range(base, utilisateur_id)?;
    Ok(serde_json::json!({
        "possible": c.patron,
        "cree_le": range.ecrit.map(|r| r.cree_le),
        "attente": range.attente.is_some(),
    }))
}

/// Donne un code neuf a la personne connectee, en attente de `confirmer`.
/// Son mot de passe est redemande : un ecran laisse ouvert ne suffit pas a
/// se fabriquer une cle du compte patron.
pub fn creer_code_sur(base: &mut Base, utilisateur_id: &str, mot_de_passe: &str) -> Result<serde_json::Value, String> {
    let c = lire_compte(base, PAR_ID, utilisateur_id)?.ok_or_else(|| "Compte introuvable.".to_string())?;
    if !c.patron {
        return Err("Le code de secours est celui du patron. Pour un autre compte, le patron remet le mot de passe.".to_string());
    }
    if !bcrypt::verify(mot_de_passe, &c.mot_de_passe).unwrap_or(false) {
        return Err("Mot de passe incorrect".to_string());
    }
    let (code, empreinte) = code_neuf()?;
    let maintenant = maintenant_iso();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let mut codes = lire_range(&mut tx, utilisateur_id)?;
    codes.attente = Some(Code { empreinte, cree_le: maintenant.clone() });
    ranger(&mut tx, utilisateur_id, &codes)?;
    journaliser(&mut tx, "code_secours_cree", &c, utilisateur_id, "app", &maintenant)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "code": code, "cree_le": maintenant }))
}

/// « Je l'ai ecrit » : le code en attente devient LE code, l'ancien papier
/// ne vaut plus rien. `cree_le` nomme celui qu'on a sous les yeux : un
/// autre donne entre-temps ne se confirme pas a sa place.
pub fn confirmer_code_sur(base: &mut Base, utilisateur_id: &str, cree_le: &str) -> Result<serde_json::Value, String> {
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let codes = lire_range(&mut tx, utilisateur_id)?;
    // Deja fait : un second envoi rend la meme chose.
    if codes.ecrit.as_ref().is_some_and(|c| c.cree_le == cree_le) {
        return Ok(serde_json::json!({ "cree_le": cree_le }));
    }
    let Some(neuf) = codes.attente.filter(|c| c.cree_le == cree_le) else {
        return Err("Ce code a été remplacé par un autre depuis. En créer un nouveau.".to_string());
    };
    ranger(&mut tx, utilisateur_id, &Codes { ecrit: Some(neuf), attente: None })?;
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "cree_le": cree_le }))
}

/// Le code a montrer et son empreinte. On hache la forme lue, pas la forme
/// ecrite : les tirets ne comptent pas.
fn code_neuf() -> Result<(String, String), String> {
    let code = regle::engendrer_code();
    let lu = regle::lire_code(&code).ok_or_else(|| "Code illisible".to_string())?;
    Ok((code, crate::auth::hasher_mot_de_passe_pub(&lu)?))
}

/// « Mot de passe oublié ? » : le code contre un nouveau mot de passe. Sans
/// session — c'est tout son but. Le code employe est mort ; celui qui le
/// remplace est rendu, en attente d'etre confirme une fois connecte.
pub fn reprendre_avec_code_sur(
    base: &mut Base,
    identifiant: &str,
    code: &str,
    nouveau_mdp: &str,
) -> Result<serde_json::Value, String> {
    let compte = lire_compte(base, PAR_IDENTIFIANT, identifiant.trim())?.filter(|c| c.actif && c.patron);
    let Some(c) = compte else { return Err(REFUS.to_string()) };
    let codes = lire_range(base, &c.id)?;
    let bon = regle::lire_code(code).is_some_and(|lu| {
        [&codes.ecrit, &codes.attente].into_iter().flatten().any(|k| bcrypt::verify(&lu, &k.empreinte).unwrap_or(false))
    });
    if !bon {
        return Err(REFUS.to_string());
    }
    // Le code est bon : dire maintenant ce qui cloche dans le mot de passe
    // n'apprend rien a personne, et le code n'est pas consomme.
    verifier_mot_de_passe(nouveau_mdp, &c.pseudo)?;

    let hash = crate::auth::hasher_mot_de_passe_pub(nouveau_mdp)?;
    let (neuf, empreinte_neuve) = code_neuf()?;
    let maintenant = maintenant_iso();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    poser_mot_de_passe(&mut tx, &c.id, &hash, CHOISI, &c.id)?;
    let neuf_range = Code { empreinte: empreinte_neuve, cree_le: maintenant.clone() };
    ranger(&mut tx, &c.id, &Codes { ecrit: None, attente: Some(neuf_range) })?;
    journaliser(&mut tx, "mot_de_passe_repris", &c, &c.id, "app", &maintenant)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "pseudo": c.pseudo, "nouveau_code": neuf, "cree_le": maintenant }))
}

/// `doit_changer_mdp` : 0, la personne l'a choisi. 1, un mot de passe
/// d'usine (l'ecran demande de le changer). 2, un PROVISOIRE que quelqu'un
/// d'autre connait : le serveur aussi l'exige, avant toute ecriture.
const CHOISI: i64 = 0;
pub const PROVISOIRE: i64 = 2;

/// Un compte entre avec un provisoire n'ecrit rien avant d'avoir choisi le
/// sien : la vente porterait son nom, faite par qui le lui a donne.
pub fn refus_si_provisoire(base: &mut Base, utilisateur_id: &str, commande: &str, ecrit: bool) -> Option<String> {
    if !ecrit || matches!(commande, "changer_mot_de_passe" | "choisir_dossier" | "oublier_dossier_memorise") {
        return None;
    }
    let etat = base
        .lire_une(
            "SELECT doit_changer_mdp FROM utilisateur_auth WHERE utilisateur_id = ?1",
            &parametres![utilisateur_id],
            |r| r.get::<i64>(0),
        )
        .ok()
        .flatten();
    (etat == Some(PROVISOIRE)).then(|| "Choisir d'abord votre mot de passe : celui-ci est provisoire.".to_string())
}

/// L'ancien papier ne doit pas rouvrir un compte qu'on vient de remettre :
/// on remet un mot de passe justement quand le papier est perdu.
fn oublier_codes(tx: &mut impl Acces, utilisateur_id: &str) -> Result<(), String> {
    tx.executer("DELETE FROM config_app WHERE cle = ?1", &parametres![cle(utilisateur_id)]).map_err(|e| e.0)?;
    Ok(())
}

/// Le mot de passe, et toutes les sessions de la personne fermees : qui
/// etait entre avec l'ancien ressort. Rend le nombre de sessions fermees.
fn poser_mot_de_passe(
    tx: &mut impl Acces,
    utilisateur_id: &str,
    hash: &str,
    etat: i64,
    par: &str,
) -> Result<u64, String> {
    tx.executer(
        "UPDATE utilisateur_auth SET mot_de_passe = ?1, doit_changer_mdp = ?2 WHERE utilisateur_id = ?3",
        &parametres![hash, etat, utilisateur_id],
    )
    .map_err(|e| e.0)?;
    crate::sessions::revoquer_utilisateur_sur(tx, utilisateur_id, par).map_err(|e| e.0)
}

/// Remet a quelqu'un d'autre un mot de passe provisoire, qu'il change a sa
/// connexion. L'acteur est celui de la session (D26), et il redonne SON mot
/// de passe : devant un ecran laisse ouvert, un vendeur entrerait sinon sous
/// le nom d'un autre.
pub fn reinitialiser_sur(
    base: &mut Base,
    acteur_id: &str,
    mdp_acteur: &str,
    utilisateur_id: &str,
    provisoire: &str,
) -> Result<serde_json::Value, String> {
    let acteur = lire_compte(base, PAR_ID, acteur_id)?.ok_or_else(|| "Compte introuvable.".to_string())?;
    let c = lire_compte(base, PAR_ID, utilisateur_id)?.ok_or_else(|| "Compte introuvable.".to_string())?;
    regle::verifier_reinitialisation(acteur.id == c.id, acteur.patron, c.tout_quelque_part, c.protege, &c.nom)?;
    if !c.actif {
        return Err(format!("Le compte de {} est désactivé : le réactiver d'abord.", c.nom));
    }
    verifier_mot_de_passe(provisoire, &c.pseudo)?;
    if !bcrypt::verify(mdp_acteur, &acteur.mot_de_passe).unwrap_or(false) {
        return Err("Votre mot de passe est incorrect.".to_string());
    }

    let hash = crate::auth::hasher_mot_de_passe_pub(provisoire)?;
    let maintenant = maintenant_iso();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let fermees = poser_mot_de_passe(&mut tx, &c.id, &hash, PROVISOIRE, acteur_id)?;
    oublier_codes(&mut tx, &c.id)?;
    journaliser(&mut tx, "mot_de_passe_reinitialise", &c, acteur_id, "app", &maintenant)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "nom": c.nom, "pseudo": c.pseudo, "sessions_fermees": fermees }))
}

/// Le dernier recours, devant la machine : `--mot-de-passe IDENTIFIANT`.
/// Rend le mot de passe provisoire a taper.
pub fn reinitialiser_au_serveur_sur(base: &mut Base, identifiant: &str) -> Result<String, String> {
    let c = lire_compte(base, PAR_IDENTIFIANT, identifiant.trim())?
        .ok_or_else(|| format!("Aucun compte « {} »", identifiant.trim()))?;
    let provisoire = regle::engendrer_provisoire();
    let hash = crate::auth::hasher_mot_de_passe_pub(&provisoire)?;
    let maintenant = maintenant_iso();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    poser_mot_de_passe(&mut tx, &c.id, &hash, PROVISOIRE, "serveur")?;
    oublier_codes(&mut tx, &c.id)?;
    journaliser(&mut tx, "mot_de_passe_reinitialise", &c, "serveur", "serveur", &maintenant)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(format!(
        "Compte de {} — identifiant : {} — mot de passe provisoire : {}\nGescom en demande un nouveau à la connexion. L'ancien code de secours ne vaut plus rien : \
         le patron en crée un autre dans Paramètres → Utilisateurs.{}",
        c.nom, c.pseudo, provisoire,
        if c.actif { "" } else { "\nATTENTION : ce compte est désactivé, il ne peut pas se connecter." }
    ))
}
