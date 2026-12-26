//! Gerer les roles et les permissions.
//!
//! Le catalogue des permissions vit dans `portes` — c'est du code, il
//! ne se modifie pas depuis l'ecran. Ce qui se modifie, c'est QUI a
//! QUOI : la liste d'un role, et les ajouts ou retraits personnels.
//!
//! ## Les trois garde-fous
//!
//! 1. Une permission hors catalogue est REFUSEE a l'ecriture. Ecrite
//!    en base, elle serait une case cochee sans effet : le role
//!    paraitrait complet et ne le serait pas.
//! 2. Un role `protege` ne se modifie ni ne se supprime. C'est le
//!    compte de secours ; sans lui, une mauvaise manipulation rendrait
//!    l'application inadministrable.
//! 3. Un role encore porte par quelqu'un ne se supprime pas. La
//!    colonne `utilisateur.role_id` est une cle etrangere : la base
//!    refuserait de toute facon, mais avec un message que personne ne
//!    comprend.

use crate::utils::maintenant_iso;

/// Le catalogue, tel qu'un ecran doit l'afficher.
pub fn lire_catalogue_permissions() -> serde_json::Value {
    serde_json::json!(crate::portes::CATALOGUE
        .iter()
        .map(|p| serde_json::json!({
            "code": p.code,
            "libelle": p.libelle,
            "groupe": p.groupe,
        }))
        .collect::<Vec<_>>())
}

/// Verifie que chaque code existe, et rend le JSON a stocker.
fn valider(permissions: &[String]) -> Result<String, String> {
    let inconnues: Vec<&String> = permissions
        .iter()
        .filter(|c| !crate::portes::existe(c))
        .collect();
    if !inconnues.is_empty() {
        return Err(format!(
            "Permission inconnue : {}. Elle ne correspond à aucune action.",
            inconnues
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut uniques: Vec<String> = permissions.to_vec();
    uniques.sort();
    uniques.dedup();
    Ok(serde_json::json!(uniques).to_string())
}

// `role`, `utilisateur`, `utilisateur_permission` ne sont pas cloisonnes :
// un caissier qui change de societe reste le meme caissier.

use crate::base::Base;
use crate::parametres;

/// Tous les roles, avec ce qu'ils permettent.
pub fn lire_roles_sur_base(base: &mut Base) -> Result<serde_json::Value, String> {
    let v: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT r.id, r.nom, COALESCE(r.permissions, '[]'),
                    COALESCE(r.acces_total, 0), COALESCE(r.protege, 0),
                    COALESCE(r.description, ''),
                    (SELECT COUNT(*) FROM utilisateur u WHERE u.role_id = r.id)
             FROM role r ORDER BY r.acces_total DESC, r.nom",
            &[],
            |r| {
                let json: String = r.get::<String>(2)?;
                let acces_total: i64 = r.get::<i64>(3)?;
                let permissions: Vec<String> = if acces_total != 0 {
                    crate::portes::CATALOGUE.iter().map(|p| p.code.to_string()).collect()
                } else {
                    serde_json::from_str::<Vec<String>>(&json)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|c| crate::portes::existe(c))
                        .collect()
                };
                Ok(serde_json::json!({
                    "id":          r.get::<String>(0)?,
                    "nom":         r.get::<String>(1)?,
                    "permissions": permissions,
                    "acces_total": acces_total != 0,
                    "protege":     r.get::<i64>(4)? != 0,
                    "description": r.get::<String>(5)?,
                    "nb_utilisateurs": r.get::<i64>(6)?,
                }))
            },
        )
        .map_err(|e| e.0)?;
    Ok(serde_json::json!(v))
}

fn compter_sur(base: &mut Base, sql: &str, params: &[crate::base::Valeur]) -> i64 {
    base.lire_une(sql, params, |r| r.get::<i64>(0)).ok().flatten().unwrap_or(0)
}

fn role_nom_protege(base: &mut Base, role_id: &str) -> Result<(String, i64), String> {
    base.lire_une(
        "SELECT nom, COALESCE(protege, 0) FROM role WHERE id = ?1",
        &parametres![role_id],
        |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Rôle introuvable".to_string())
}

pub fn creer_role_sur_base(
    base: &mut Base,
    nom: String,
    description: Option<String>,
    permissions: Vec<String>,
) -> Result<serde_json::Value, String> {
    let nom = nom.trim().to_lowercase();
    if nom.is_empty() {
        return Err("Le nom du rôle est obligatoire".to_string());
    }
    if compter_sur(base, "SELECT COUNT(*) FROM role WHERE nom = ?1", &parametres![nom.clone()]) > 0 {
        return Err(format!("Le rôle « {nom} » existe déjà"));
    }
    let liste = valider(&permissions)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = maintenant_iso();
    base.executer(
        "INSERT INTO role
           (id, nom, permissions, acces_total, protege, description,
            cree_le, modifie_le, origine)
         VALUES (?1, ?2, ?3, 0, 0, CAST(?4 AS TEXT), ?5, ?5, 'app')",
        &parametres![id.clone(), nom.clone(), liste, description, now],
    )
    .map_err(|e| e.0)?;
    Ok(serde_json::json!({ "id": id, "nom": nom }))
}

pub fn modifier_role_sur_base(
    base: &mut Base,
    role_id: String,
    description: Option<String>,
    permissions: Vec<String>,
) -> Result<serde_json::Value, String> {
    let (nom, protege) = role_nom_protege(base, &role_id)?;
    if protege != 0 {
        return Err(format!(
            "Le rôle « {nom} » ne se modifie pas : c'est le compte de secours, \
             celui qui permet de réparer les autres."
        ));
    }
    let liste = valider(&permissions)?;
    base.executer(
        "UPDATE role SET permissions = ?1, description = CAST(?2 AS TEXT), modifie_le = ?3
         WHERE id = ?4",
        &parametres![liste, description, maintenant_iso(), role_id.clone()],
    )
    .map_err(|e| e.0)?;
    Ok(serde_json::json!({ "id": role_id, "nom": nom }))
}

pub fn supprimer_role_sur_base(base: &mut Base, role_id: String) -> Result<serde_json::Value, String> {
    let (nom, protege) = role_nom_protege(base, &role_id)?;
    if protege != 0 {
        return Err(format!("Le rôle « {nom} » ne se supprime pas."));
    }
    let porteurs = compter_sur(
        base,
        "SELECT COUNT(*) FROM utilisateur WHERE role_id = ?1",
        &parametres![role_id.clone()],
    );
    if porteurs > 0 {
        return Err(format!(
            "{porteurs} utilisateur(s) ont encore le rôle « {nom} ». \
             Leur en donner un autre d'abord."
        ));
    }
    base.executer("DELETE FROM role WHERE id = ?1", &parametres![role_id]).map_err(|e| e.0)?;
    Ok(serde_json::json!({ "supprime": nom }))
}

/// Ce qu'une personne peut, et d'ou ca vient.
///
/// L'origine compte pour l'ecran : « vient du rôle » ne se decoche pas
/// de la meme facon qu'« ajouté à cette personne ».
pub fn lire_permissions_utilisateur_sur_base(
    base: &mut Base,
    utilisateur_id: String,
) -> Result<serde_json::Value, String> {
    let role: String = base
        .lire_une(
            "SELECT r.nom FROM utilisateur u
             JOIN role r ON r.id = u.role_id WHERE u.id = ?1",
            &parametres![utilisateur_id.clone()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Utilisateur introuvable".to_string())?;

    let effectives = crate::portes::permissions_de_sur(base, &utilisateur_id, &role);

    let reglages: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT permission, accorde FROM utilisateur_permission WHERE utilisateur_id = ?1",
            &parametres![utilisateur_id.clone()],
            |r| {
                Ok(serde_json::json!({
                    "permission": r.get::<String>(0)?,
                    "accorde":    r.get::<i64>(1)? != 0,
                }))
            },
        )
        .map_err(|e| e.0)?;

    let mut liste: Vec<String> = effectives.into_iter().collect();
    liste.sort();
    Ok(serde_json::json!({
        "utilisateur_id": utilisateur_id,
        "role": role,
        "effectives": liste,
        "reglages": reglages,
    }))
}

/// Ajoute, retire, ou revient au role.
///
/// `accorde = None` efface le reglage personnel : la permission
/// redevient ce que le role en dit. Sans ce troisieme etat, « revenir a
/// la normale » demanderait de savoir ce que le role accordait.
pub fn definir_permission_utilisateur_sur_base(
    base: &mut Base,
    utilisateur_id: String,
    permission: String,
    accorde: Option<bool>,
    par: Option<String>,
) -> Result<serde_json::Value, String> {
    if !crate::portes::existe(&permission) {
        return Err(format!(
            "Permission inconnue : « {permission} ». Elle ne correspond à aucune action."
        ));
    }
    if compter_sur(base, "SELECT COUNT(*) FROM utilisateur WHERE id = ?1", &parametres![utilisateur_id.clone()]) == 0 {
        return Err("Utilisateur introuvable".to_string());
    }
    match accorde {
        None => {
            base.executer(
                "DELETE FROM utilisateur_permission
                 WHERE utilisateur_id = ?1 AND permission = ?2",
                &parametres![utilisateur_id.clone(), permission],
            )
            .map_err(|e| e.0)?;
        }
        Some(valeur) => {
            base.executer(
                "INSERT INTO utilisateur_permission
                   (utilisateur_id, permission, accorde, cree_le, cree_par)
                 VALUES (?1, ?2, ?3, ?4, CAST(?5 AS TEXT))
                 ON CONFLICT (utilisateur_id, permission)
                 DO UPDATE SET accorde = ?3, cree_le = ?4, cree_par = ?5",
                &parametres![utilisateur_id.clone(), permission, valeur as i64, maintenant_iso(), par],
            )
            .map_err(|e| e.0)?;
        }
    }
    lire_permissions_utilisateur_sur_base(base, utilisateur_id)
}
