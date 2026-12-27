//! Authentification avec bcrypt — plus simple qu'argon2, pas de dépendance rand_core.

use crate::utils::maintenant_iso;

// =====================================================================
//  Hashage bcrypt
// =====================================================================

pub fn hasher_mot_de_passe_pub(mdp: &str) -> Result<String, String> {
    bcrypt::hash(mdp, bcrypt::DEFAULT_COST)
        .map_err(|e| format!("Erreur hashage : {}", e))
}

// =====================================================================
//  LA CONNEXION
// =====================================================================

use crate::base::Base;
use crate::parametres;

/// Le meme message pour « identifiant inconnu » et « mot de passe
/// faux ».
///
/// Les distinguer revient a confirmer qu'un compte existe a qui essaie
/// des noms au hasard.
const REFUS: &str = "Identifiant ou mot de passe incorrect";

pub fn connexion_sur(
    base: &mut Base,
    identifiant: String,
    mot_de_passe: String,
) -> Result<serde_json::Value, String> {
    let ligne = base
        .lire_une(
            "SELECT ua.utilisateur_id, ua.mot_de_passe, ua.doit_changer_mdp,
                    u.nom, r.nom
             FROM utilisateur_auth ua
             JOIN utilisateur u ON u.id = ua.utilisateur_id
             JOIN role r        ON r.id = u.role_id
             WHERE (ua.pseudo = ?1 OR ua.email = ?1) AND u.actif = 1",
            &parametres![identifiant],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<i64>(2)?,
                    r.get::<String>(3)?,
                    r.get::<String>(4)?,
                ))
            },
        )
        .map_err(|e| e.0)?;

    let Some((utilisateur_id, hash_stocke, doit_changer, nom, role)) = ligne else {
        return Err(REFUS.to_string());
    };

    if !bcrypt::verify(&mot_de_passe, &hash_stocke).unwrap_or(false) {
        return Err(REFUS.to_string());
    }

    let _ = base.executer(
        "UPDATE utilisateur_auth SET derniere_connexion = ?1 WHERE utilisateur_id = ?2",
        &parametres![maintenant_iso(), utilisateur_id.clone()],
    );

    let mut permissions: Vec<String> =
        crate::portes::permissions_de_sur(base, &utilisateur_id, &role)
            .into_iter()
            .collect();
    permissions.sort();

    Ok(serde_json::json!({
        "id":               utilisateur_id,
        "nom":              nom,
        "role":             role,
        "permissions":      permissions,
        "doit_changer_mdp": doit_changer != 0,
    }))
}

pub fn changer_mot_de_passe_sur(
    base: &mut Base,
    utilisateur_id: String,
    ancien_mdp: String,
    nouveau_mdp: String,
) -> Result<(), String> {
    changer_et_fermer_sur(base, utilisateur_id, ancien_mdp, nouveau_mdp, "")
}

/// Le meme geste, et les AUTRES sessions de la personne se ferment (D73) :
/// qui connaissait l'ancien mot de passe — le provisoire surtout — ne reste
/// pas entre sous son nom. `session` : celle qui demande, gardee.
pub fn changer_et_fermer_sur(
    base: &mut Base,
    utilisateur_id: String,
    ancien_mdp: String,
    nouveau_mdp: String,
    session: &str,
) -> Result<(), String> {
    let hash_stocke = base
        .lire_une(
            "SELECT mot_de_passe FROM utilisateur_auth WHERE utilisateur_id = ?1",
            &parametres![utilisateur_id.clone()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Utilisateur introuvable".to_string())?;

    if !bcrypt::verify(&ancien_mdp, &hash_stocke).unwrap_or(false) {
        return Err("Ancien mot de passe incorrect".to_string());
    }
    if nouveau_mdp.len() < 6 {
        return Err("Le mot de passe doit contenir au moins 6 caractères".to_string());
    }
    // D73 : sinon le mot de passe provisoire, que son auteur connait, resterait.
    if nouveau_mdp == ancien_mdp {
        return Err("Le nouveau mot de passe est le même que l'ancien.".to_string());
    }

    let nouveau_hash = hasher_mot_de_passe_pub(&nouveau_mdp)?;
    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "UPDATE utilisateur_auth SET mot_de_passe = ?1, doit_changer_mdp = 0
         WHERE utilisateur_id = ?2",
        &parametres![nouveau_hash, utilisateur_id.clone()],
    )
    .map_err(|e| e.0)?;
    tx.executer(
        "UPDATE session_reseau SET revoque_le = ?1, revoque_par = ?2
         WHERE utilisateur_id = ?2 AND id <> ?3 AND revoque_le IS NULL",
        &parametres![maintenant_iso(), utilisateur_id, session],
    )
    .map_err(|e| e.0)?;
    tx.valider().map_err(|e| e.0)
}

pub fn lire_utilisateurs_sur(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    base.lire_plusieurs(
        "SELECT u.id, u.nom, r.nom, ua.pseudo, ua.email,
                ua.derniere_connexion, u.actif
         FROM utilisateur u
         JOIN role r ON r.id = u.role_id
         LEFT JOIN utilisateur_auth ua ON ua.utilisateur_id = u.id
         ORDER BY r.nom ASC, u.nom ASC",
        &[],
        |r| {
            Ok(serde_json::json!({
                "id":                 r.get::<String>(0)?,
                "nom":                r.get::<String>(1)?,
                "role":               r.get::<String>(2)?,
                "pseudo":             r.get::<Option<String>>(3)?,
                "email":              r.get::<Option<String>>(4)?,
                "derniere_connexion": r.get::<Option<String>>(5)?,
                "actif":              r.get::<i64>(6)? != 0,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Cree un utilisateur et son acces, sur l'un ou l'autre moteur.
/// `utilisateur`, `utilisateur_auth`, `role` ne sont pas cloisonnes.
pub fn creer_utilisateur_sur_base(
    base: &mut Base,
    nom: String,
    pseudo: String,
    email: Option<String>,
    mot_de_passe: String,
    role_nom: String,
    auteur_id: String,
) -> Result<String, String> {
    if mot_de_passe.len() < 6 {
        return Err("Le mot de passe doit contenir au moins 6 caractères".to_string());
    }
    let maintenant = maintenant_iso();
    let dossier = base.dossier().to_string();
    let role_id: String = base
        .lire_une("SELECT id FROM role WHERE nom = ?1", &parametres![role_nom.clone()], |r| r.get::<String>(0))
        .map_err(|e| e.0)?
        .ok_or_else(|| format!("Rôle '{}' introuvable", role_nom))?;
    let utilisateur_id = uuid::Uuid::new_v4().to_string();
    let hash = hasher_mot_de_passe_pub(&mot_de_passe)?;

    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "INSERT INTO utilisateur (id, nom, role_id, actif, cree_le, modifie_le, origine)
         VALUES (?1, ?2, ?3, 1, ?4, ?4, 'app')",
        &parametres![utilisateur_id.clone(), nom.clone(), role_id, maintenant.clone()],
    )
    .map_err(|e| e.0)?;
    tx.executer(
        "INSERT INTO utilisateur_auth (utilisateur_id, pseudo, email, mot_de_passe, doit_changer_mdp)
         VALUES (?1, ?2, CAST(?3 AS TEXT), ?4, 0)",
        &parametres![utilisateur_id.clone(), pseudo, email, hash],
    )
    .map_err(|e| e.0)?;
    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1, 'utilisateur_cree', 'utilisateur', ?2, ?3, ?4, 'app', ?5, ?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), utilisateur_id.clone(), auteur_id,
            format!(r#"{{"nom":"{}","role":"{}"}}"#, nom, role_nom), maintenant, dossier
        ],
    );
    tx.valider().map_err(|e| e.0)?;
    Ok(utilisateur_id)
}

/// D6 : redonne le role `superadmin` a un compte existant, cherche par
/// pseudo. Une commande du SERVEUR, jamais servie par HTTP : il faut
/// etre devant la machine. Un compte de secours livre, lui, serait
/// utilisable depuis n'importe quelle caisse du magasin.
///
/// Le role se suffit : `verifier_permission_sur` laisse passer
/// `superadmin` avant toute lecture des permissions (portes.rs).
pub fn promouvoir_superadmin_sur(base: &mut Base, pseudo: &str) -> Result<String, String> {
    let role_id: String = base
        .lire_une(
            "SELECT id FROM role WHERE nom = ?1",
            &parametres![crate::portes::SUPERADMIN],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| {
            "Le rôle superadmin est introuvable — la base est-elle amorcée ?".to_string()
        })?;

    let (utilisateur_id, nom, role_actuel): (String, String, String) = base
        .lire_une(
            "SELECT u.id, u.nom, COALESCE(r.nom, '')
             FROM utilisateur u
             JOIN utilisateur_auth ua ON ua.utilisateur_id = u.id
             LEFT JOIN role r ON r.id = u.role_id
             WHERE ua.pseudo = ?1",
            &parametres![pseudo],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| format!("Aucun compte « {pseudo} »"))?;

    if role_actuel == crate::portes::SUPERADMIN {
        return Ok(format!("{nom} porte déjà le rôle superadmin — rien à faire."));
    }

    let maintenant = maintenant_iso();
    let dossier = base.dossier().to_string();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "UPDATE utilisateur SET role_id = ?1, modifie_le = ?2 WHERE id = ?3",
        &parametres![role_id, maintenant.clone(), utilisateur_id.clone()],
    )
    .map_err(|e| e.0)?;
    // Le geste de secours est un changement de droits comme un autre :
    // il s'écrit au journal, append-only. Le detail est serialise, pas
    // assemble a la main : un nom qui porte un guillemet ou une barre
    // oblique inverse produisait un JSON que plus rien ne relisait.
    tx.executer(
        "INSERT INTO journal
           (id, type_evenement, entite_type, entite_id, auteur_id,
            nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1, 'role_change', 'utilisateur', ?2, 'serveur', ?3, 'serveur', ?4, ?5)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            utilisateur_id,
            serde_json::json!({ "nom": nom, "role": crate::portes::SUPERADMIN }).to_string(),
            maintenant,
            dossier
        ],
    )
    .map_err(|e| e.0)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(format!("{nom} porte maintenant le rôle superadmin."))
}

/// Desactive ou reactive un compte (v3, C-4).
///
/// Desactiver ferme ses sessions **dans le meme geste**. Avant, un
/// compte mis a `actif = 0` gardait ses sessions « ouvertes » en base :
/// le jeton etait refuse a l'appel suivant, mais la liste des sessions
/// le montrait toujours connecte, et rien ne disait qu'il avait ete
/// coupe. Ici, la desactivation, la fermeture des sessions et la ligne
/// du journal s'ecrivent ensemble ou pas du tout.
///
/// Refuse : son propre compte (on ne s'enferme pas dehors), un compte
/// au role protege (superadmin, le compte de secours), et le dernier
/// compte actif a qui son role donne tout — sans lui, plus personne ne
/// peut rien reactiver.
pub fn activer_utilisateur_sur(
    base: &mut Base,
    utilisateur_id: &str,
    actif: bool,
) -> Result<serde_json::Value, String> {
    let par = crate::argent::id_utilisateur_courant_sur(base);
    let (nom, role, protege, acces_total, etait_actif): (String, String, bool, bool, bool) = base
        .lire_une(
            "SELECT u.nom, r.nom, COALESCE(r.protege, 0), COALESCE(r.acces_total, 0), u.actif
             FROM utilisateur u JOIN role r ON r.id = u.role_id
             WHERE u.id = ?1",
            &parametres![utilisateur_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<i64>(2)? != 0, r.get::<i64>(3)? != 0, r.get::<i64>(4)? != 0)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Compte introuvable.".to_string())?;

    if !actif {
        if utilisateur_id == par {
            return Err("On ne désactive pas son propre compte.".to_string());
        }
        if protege || role == crate::portes::SUPERADMIN {
            return Err(format!(
                "Le compte « {nom} » porte le rôle protégé {role} : il ne se désactive pas."
            ));
        }
        if acces_total {
            let autres: i64 = base
                .lire_une(
                    "SELECT CAST(COUNT(*) AS BIGINT) FROM utilisateur u JOIN role r ON r.id = u.role_id
                     WHERE u.actif = 1 AND r.acces_total = 1 AND u.id <> ?1",
                    &parametres![utilisateur_id],
                    |r| r.get::<i64>(0),
                )
                .map_err(|e| e.0)?
                .unwrap_or(0);
            if autres == 0 {
                return Err(format!(
                    "« {nom} » est le dernier compte {role} actif : sans lui, plus personne ne \
                     pourrait réactiver les autres."
                ));
            }
        }
    }
    if actif == etait_actif {
        return Ok(serde_json::json!({ "actif": actif, "sessions_fermees": 0 }));
    }

    let maintenant = maintenant_iso();
    let dossier = base.dossier().to_string();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "UPDATE utilisateur SET actif = ?1, modifie_le = ?2 WHERE id = ?3",
        &parametres![actif as i64, maintenant.clone(), utilisateur_id],
    )
    .map_err(|e| e.0)?;
    let fermees = if actif {
        0
    } else {
        crate::sessions::revoquer_utilisateur_sur(&mut tx, utilisateur_id, &par).map_err(|e| e.0)?
    };
    tx.executer(
        "INSERT INTO journal
           (id, type_evenement, entite_type, entite_id, auteur_id,
            nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1, ?2, 'utilisateur', ?3, ?4, ?5, 'app', ?6, ?7)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            if actif { "utilisateur_reactive" } else { "utilisateur_desactive" },
            utilisateur_id,
            par,
            serde_json::json!({ "nom": nom, "sessions_fermees": fermees }).to_string(),
            maintenant,
            dossier
        ],
    )
    .map_err(|e| e.0)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "actif": actif, "sessions_fermees": fermees }))
}
