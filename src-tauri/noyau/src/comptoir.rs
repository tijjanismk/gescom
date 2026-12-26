//! Le comptoir : ce que l'ecran de vente appelle en plus du catalogue.
//!
//! Creation rapide d'un client ou d'un article au moment de vendre,
//! stock consolide de tous les depots, reglage du scanner. Rien de
//! spectaculaire — mais sans ces quatre-la, un poste caisse ouvre
//! l'ecran de vente et bute des le premier client inconnu.
//!
//! `creer_client_rapide` fabrique un code client, et deux formats de
//! code entre le comptoir et la caisse seraient une confusion durable
//! sur les pieces deja imprimees.

use crate::utils::maintenant_iso;

// =====================================================================
//  CLIENTS — ce qui manquait au portage
// =====================================================================
//
// Ces deux commandes etaient restees dans le crate applicatif, sans
// raison : elles ne touchent ni a l'ecran ni au systeme, ce sont des
// commandes metier comme les autres. Une caisse en reseau les executait
// donc sur SA base locale — vide. Modifier un client y semblait
// reussir, et la modification n'existait nulle part.

/// Pose sur chaque client ce qu'il doit, et range du plus endette au
/// moins ; a dette egale, l'ordre des noms.
fn avec_creances(mut clients: Vec<serde_json::Value>, creances: &[crate::creances::Creance]) -> Vec<serde_json::Value> {
    let dus = crate::creances::par_client(creances);
    for c in clients.iter_mut() {
        c["total_creances"] = c["id"].as_str().and_then(|id| dus.get(id)).copied().unwrap_or(0).into();
    }
    clients.sort_by_key(|c| std::cmp::Reverse(c["total_creances"].as_i64()));
    clients
}

use crate::base::Base;

/// Le prochain code client du dossier courant : le plus grand deja pris,
/// plus un (D28). Comme `client.code` est unique sur TOUTE la base, un
/// dossier autre que celui d'origine prefixe ses codes de son propre
/// code (« QUINC-CLIENT00001 ») : deux dossiers ne se marchent pas
/// dessus. Sert au comptoir et aux prospects (`crm`) — un seul format.
pub fn prochain_code_client_sur(base: &mut impl crate::base::Acces) -> Result<String, String> {
    let dossier = base.dossier().to_string();
    let prefixe = crate::dossiers::prefixe_de_code_sur(base)?;
    let dernier: Option<i64> = base
        .lire_une(
            // `LENGTH(?2) + 7` et non un entier lie : PostgreSQL typerait
            // le parametre d'apres le CAST et refuserait un i64.
            "SELECT MAX(CAST(SUBSTR(code, LENGTH(?2) + 7) AS BIGINT)) FROM client
             WHERE dossier_id = ?1 AND code LIKE ?3",
            &parametres![dossier, prefixe.clone(), format!("{prefixe}CLIENT_____")],
            |r| r.get::<Option<i64>>(0),
        )
        .map_err(|e| e.0)?
        .flatten();
    Ok(crate::coeur::tiers::code_client_suivant(&prefixe, dernier))
}
use crate::parametres;

/// L'identifiant de l'utilisateur courant, sur l'un ou l'autre moteur.
///
/// Le repli sur « system » est deliberе : une operation ne doit jamais
/// echouer parce qu'on ne sait pas QUI la fait — elle doit s'ecrire, et
/// le journal dira qu'on ne savait pas.
fn auteur_courant(base: &mut Base) -> String {
    if let Some(id) = crate::auteur::courant() {
        return id;
    }
    base.lire_une(
        "SELECT id FROM utilisateur WHERE actif = 1 ORDER BY cree_le LIMIT 1",
        &[],
        |r| r.get::<String>(0),
    )
    .ok()
    .flatten()
    .unwrap_or_else(|| "system".to_string())
}

pub fn creer_client_rapide_sur(
    base: &mut Base,
    nom: String,
    telephone: Option<String>,
) -> Result<serde_json::Value, String> {
    let now = maintenant_iso();
    let id = uuid::Uuid::new_v4().to_string();
    let auteur = auteur_courant(base);
    let dossier = base.dossier().to_string();

    // Le code suit le PLUS GRAND deja pris dans le dossier, jamais le
    // nombre de clients (D28) — voir `creer_client_rapide`. Un seul
    // generateur pour tous les clients du dossier, prospects compris
    // (`crm::creer_prospect_sur`) : deux formats de code sur la meme
    // table seraient une confusion durable.
    let code = prochain_code_client_sur(base)?;

    base.executer(
        "INSERT INTO client
           (id, code, nom, telephone, est_generique, actif,
            cree_le, modifie_le, cree_par, modifie_par, origine, dossier_id)
         VALUES (?1,?2,?3,?4,0,1,?5,?5,?6,?6,'app',?7)",
        &parametres![
            id.clone(),
            code.clone(),
            nom.clone(),
            telephone.clone(),
            now,
            auteur,
            dossier
        ],
    )
    .map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "id": id, "code": code, "nom": nom, "telephone": telephone
    }))
}

pub fn creer_article_rapide_sur(
    base: &mut Base,
    nom: String,
    unite_base: String,
    prix_reference: i64,
    prix_achat: Option<i64>,
    // D45 : le seuil d'alerte, saisi a la reception (Achats) ; vide :
    // celui du dossier.
    seuil_alerte: Option<f64>,
) -> Result<serde_json::Value, String> {
    let nom = nom.trim().to_string();
    if nom.is_empty() {
        return Err("Le nom de l'article est obligatoire".to_string());
    }
    if let Some(s) = seuil_alerte {
        crate::coeur::stock::verifier_seuil(s)?;
    }

    // Un doublon de nom casse l'import CSV, qui rapproche les articles
    // par leur nom et en mettrait deux a jour a la fois. La recherche
    // porte sur TOUS les dossiers : l'article est commun, « CIMAF » ne se
    // saisit pas deux fois sous pretexte qu'un autre dossier l'a deja
    // fait. D44 : sans la casse ni les espaces en trop.
    let dossier = base.dossier().to_string();
    crate::catalogue_csv::refuser_doublon_article_sur(base, &nom)?;
    // D43 : un article neuf prend la TVA par defaut du dossier.
    let tva = crate::assistant::taux_nouvel_article_sur(base);

    let now = maintenant_iso();
    let art_id = uuid::Uuid::new_v4().to_string();
    let unite_id = uuid::Uuid::new_v4().to_string();
    let auteur = auteur_courant(base);

    let depot_id = base
        .lire_une(
            "SELECT id FROM depot
             WHERE est_defaut = 1 AND actif = 1 AND dossier_id = ?1 LIMIT 1",
            &parametres![dossier.clone()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Aucun magasin actif".to_string())?;

    // Une TRANSACTION : l'article, son unite et sa ligne de stock
    // forment un tout. Un article sans unite de vente ne se vend pas,
    // et il faudrait le reparer a la main dans la base.
    let mut tx = base.transaction().map_err(|e| e.0)?;

    // Ni `article` ni `unite_vente` ne portent `dossier_id` : ils sont
    // communs a tous les dossiers.
    tx.executer(
        "INSERT INTO article
           (id, nom, unite_base, gere_en_stock, attributs, actif,
            dernier_prix_achat, cree_le, modifie_le, cree_par, modifie_par,
            origine, taux_tva_defaut, seuil_alerte)
         VALUES (?1,?2,?3,1,'{}',1,?4,?5,?5,?6,?6,'app',?7,CAST(?8 AS DOUBLE PRECISION))",
        &parametres![
            art_id.clone(),
            nom.clone(),
            unite_base.clone(),
            prix_achat,
            now.clone(),
            auteur.clone(),
            tva,
            seuil_alerte,
        ],
    )
    .map_err(|e| e.0)?;

    tx.executer(
        "INSERT INTO unite_vente
           (id, article_id, libelle, facteur, prix_reference, actif,
            cree_le, modifie_le, cree_par, modifie_par, origine)
         VALUES (?1,?2,?3,1.0,?4,1,?5,?5,?6,?6,'app')",
        &parametres![
            unite_id.clone(),
            art_id.clone(),
            unite_base.clone(),
            prix_reference,
            now,
            auteur,
        ],
    )
    .map_err(|e| e.0)?;

    tx.executer(
        "INSERT INTO stock_depot (id, article_id, depot_id, quantite, dossier_id)
         VALUES (?1,?2,?3,0,?4)
         ON CONFLICT (article_id, depot_id) DO NOTHING",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            art_id.clone(),
            depot_id,
            dossier
        ],
    )
    .map_err(|e| e.0)?;

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "id": art_id, "nom": nom, "unite_base": unite_base, "stock": 0.0,
        "unites": [{"id": unite_id, "libelle": unite_base,
                    "facteur": 1.0, "prix_reference": prix_reference}]
    }))
}

/// Modifie la fiche d'un client.
pub fn modifier_client_sur(
    base: &mut Base,
    client_id: String,
    nom: String,
    telephone: Option<String>,
    adresse: Option<String>,
    email: Option<String>,
    nif: Option<String>,
) -> Result<(), String> {
    if nom.trim().is_empty() {
        return Err("Le nom est obligatoire".to_string());
    }

    let dossier = base.dossier().to_string();
    let est_generique = base
        .lire_une(
            "SELECT est_generique FROM client WHERE id = ?1 AND dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Client introuvable".to_string())?;

    if est_generique == 1 {
        return Err("Le client générique ne se modifie pas : il regroupe toutes les \
                    ventes au comptant."
            .to_string());
    }

    let now = maintenant_iso();
    let auteur = auteur_courant(base);
    // `vide` plutot que la chaine vide : un champ efface doit redevenir
    // NULL, sinon les ecrans affichent une ligne vide au lieu de rien.
    let vide = |o: Option<String>| o.filter(|s| !s.trim().is_empty());

    // D35 : ses factures emises gardent le nom sous lequel elles l'ont
    // ete. Hors transaction sans risque : figer le nom EN COURS est vrai
    // meme si la modification qui suit echoue.
    crate::passage::figer_noms_sur(base, &client_id)?;

    base.executer(
        "UPDATE client
         SET nom = ?1, telephone = ?2, adresse = ?3, email = ?4, nif = ?5,
             modifie_le = ?6, modifie_par = ?7
         WHERE id = ?8 AND dossier_id = ?9",
        &parametres![
            nom.trim(),
            vide(telephone),
            vide(adresse),
            vide(email),
            vide(nif),
            now.clone(),
            auteur.clone(),
            client_id.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    let _ = base.executer(
        "INSERT INTO journal
           (id, type_evenement, entite_type, entite_id, auteur_id,
            nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'client_modifie','client',?2,?3,?4,'app',?5,?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            client_id,
            auteur,
            format!("{{\"nom\":\"{}\"}}", nom.trim().replace('"', "'")),
            now,
            dossier
        ],
    );

    Ok(())
}

/// Les clients et ce qu'ils doivent, du plus endette au moins. Une vente
/// annulee ou irrecouvrable n'est pas une creance (I4).
pub fn lire_clients_avec_creances_sur(
    base: &mut Base,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let clients = base.lire_plusieurs(
        "SELECT c.id, c.code, c.nom, c.telephone,
                COUNT(DISTINCT v.id) as nb_ventes
         FROM client c
         LEFT JOIN vente v ON v.client_id = c.id
         WHERE c.actif = 1 AND c.est_generique = 0 AND c.dossier_id = ?1
         GROUP BY c.id, c.code, c.nom, c.telephone
         ORDER BY c.nom ASC",
        &parametres![dossier],
        |r| {
            Ok(serde_json::json!({
                "id": r.get::<String>(0)?,
                "code": r.get::<String>(1)?,
                "nom": r.get::<String>(2)?,
                "telephone": r.get::<Option<String>>(3)?,
                "nb_ventes": r.get::<i64>(4)?,
            }))
        },
    )
    .map_err(|e| e.0)?;
    Ok(avec_creances(clients, &crate::creances::ouvertes_sur(base)?))
}

/// Le scanner de codes-barres est-il actif ?
pub fn lire_config_scanner_sur(base: &mut Base) -> Result<bool, String> {
    Ok(base
        .lire_une(
            "SELECT valeur FROM config_app WHERE cle = 'scanner_actif'",
            &[],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .map(|v| v == "1")
        .unwrap_or(false))
}
