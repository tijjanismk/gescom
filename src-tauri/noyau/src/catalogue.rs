//! Les lectures du comptoir : clients, dépôts, articles.
//!
//! ## Pourquoi celles-ci d'abord
//!
//! Ce sont les cinq commandes qu'un poste caisse appelle avant de
//! pouvoir afficher quoi que ce soit. Tant qu'elles ne passent pas par
//! le serveur, une caisse connectée montre un écran vide — et rien ne
//! sert de porter `creer_vente` avant de pouvoir choisir un client.
//!
//! Elles ne touchent à rien : que des `SELECT`. C'est ce qui en fait le
//! bon premier lot d'une migration qui doit se faire domaine par
//! domaine — on éprouve le chemin serveur sans risquer une écriture
//! d'argent.

use serde_json::{json, Value};

use crate::base::{Base, Resultat};
use crate::parametres;

pub fn lire_clients_sur(base: &mut Base) -> Result<Vec<Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        // D35 : pas les fiches de passage (passage::lire_passages_sur).
        "SELECT id, code, nom, telephone FROM client
         WHERE actif = 1 AND statut <> 'passage' AND dossier_id = ?1 ORDER BY nom ASC",
        &parametres![dossier],
        |r| {
            Ok(json!({
                "id": r.get::<String>(0)?,
                "code": r.get::<String>(1)?,
                "nom": r.get::<String>(2)?,
                "telephone": r.get::<Option<String>>(3)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Le client de passage — celui des ventes au comptant (D40).
pub fn lire_client_generique_sur(base: &mut Base) -> Result<Value, String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        // D35 : le « Comptant », jamais une fiche de passage.
        "SELECT id, code, nom FROM client
         WHERE est_generique = 1 AND statut <> 'passage' AND dossier_id = ?1
         ORDER BY cree_le, id LIMIT 1",
        &parametres![dossier],
        |r| {
            Ok(json!({
                "id": r.get::<String>(0)?,
                "code": r.get::<String>(1)?,
                "nom": r.get::<String>(2)?,
            }))
        },
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Aucun client générique".to_string())
}

pub fn lire_depots_sur(base: &mut Base) -> Result<Vec<Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT id, nom, est_defaut FROM depot
         WHERE actif = 1 AND dossier_id = ?1
         ORDER BY est_defaut DESC, nom ASC",
        &parametres![dossier],
        |r| {
            Ok(json!({
                "id": r.get::<String>(0)?,
                "nom": r.get::<String>(1)?,
                "est_defaut": r.get::<i64>(2)? != 0,
            }))
        },
    )
    .map_err(|e| e.0)
}

pub fn lire_depot_defaut_sur(base: &mut Base) -> Result<Value, String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        "SELECT id, nom FROM depot
         WHERE est_defaut = 1 AND dossier_id = ?1 LIMIT 1",
        &parametres![dossier],
        |r| {
            Ok(json!({
                "id": r.get::<String>(0)?,
                "nom": r.get::<String>(1)?,
            }))
        },
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Aucun magasin par défaut".to_string())
}

/// Le depot a servir : celui demande s'il existe et vit, sinon le
/// defaut.
///
/// Un depot inconnu ou desactive ne doit pas faire echouer l'ecran —
/// il se retrouve memorise dans la barre laterale bien apres avoir ete
/// ferme, et le commercant ne comprendrait pas pourquoi sa caisse
/// refuse de s'ouvrir.
fn depot_a_servir(base: &mut Base, demande: Option<String>) -> Resultat<String> {
    let dossier = base.dossier().to_string();
    if let Some(d) = demande.filter(|d| !d.is_empty()) {
        // Le filtre de dossier compte ici AUTANT que le `actif = 1` :
        // un identifiant memorise dans la barre laterale pourrait
        // designer le magasin d'une autre societe, et la caisse
        // servirait son stock sans rien signaler.
        if let Some(id) = base.lire_une(
            "SELECT id FROM depot WHERE id = ?1 AND actif = 1 AND dossier_id = ?2",
            &parametres![d, dossier.clone()],
            |r| r.get::<String>(0),
        )? {
            return Ok(id);
        }
    }
    base.lire_une(
        "SELECT id FROM depot
         WHERE est_defaut = 1 AND actif = 1 AND dossier_id = ?1 LIMIT 1",
        &parametres![dossier],
        |r| r.get::<String>(0),
    )?
    .ok_or_else(|| crate::base::Erreur("Aucun magasin par défaut".into()))
}

/// Le catalogue du point de vente, avec le stock du dépôt demandé.
///
/// `voir_prix_achat` : l'appelant decide. Le serveur le donne toujours,
/// puis masque selon la PERMISSION `achats:lire_prix` (`coeur::lecture`) — un
/// comptable qui l'a le lit, un role taille sur mesure aussi.
pub fn lire_articles_avec_unites_sur(
    base: &mut Base,
    voir_prix_achat: bool,
    depot_id: Option<String>,
) -> Result<Vec<Value>, String> {
    let est_patron = voir_prix_achat;
    let boutique = crate::assistant::tva_boutique_sur(base);
    let depot_id = depot_a_servir(base, depot_id).map_err(|e| e.0)?;
    let dossier = base.dossier().to_string();

    // `article` et `unite_vente` sont communs a tous les dossiers (D3 du
    // plan multi-societe) : pas de filtre dessus. Le stock, lui, reste
    // celui d'UN magasin d'UN dossier — le filtre porte sur `stock_depot`,
    // dans la jointure et non le WHERE, pour ne pas transformer le LEFT
    // JOIN en INNER quand un article n'a encore aucun stock ici.
    let lignes = base
        .lire_plusieurs(
            "SELECT a.id, a.nom, a.unite_base, a.dernier_prix_achat,
                    u.id, u.libelle, u.facteur, u.prix_reference,
                    COALESCE(sd.quantite, 0) as stock,
                    COALESCE(a.taux_tva_defaut, 0.0) as taux_tva_defaut,
                    a.code_barre
             FROM article a
             JOIN unite_vente u ON u.article_id = a.id AND u.actif = 1
             LEFT JOIN stock_depot sd
                 ON sd.article_id = a.id AND sd.depot_id = ?1 AND sd.dossier_id = ?2
             WHERE a.actif = 1
             ORDER BY a.nom, u.facteur ASC",
            &parametres![depot_id, dossier],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<Option<i64>>(3)?,
                    r.get::<String>(4)?,
                    r.get::<String>(5)?,
                    r.get::<f64>(6)?,
                    r.get::<i64>(7)?,
                    r.get::<f64>(8)?,
                    r.get::<f64>(9)?,
                    r.get::<Option<String>>(10)?,
                ))
            },
        )
        .map_err(|e| e.0)?;

    let mut articles: Vec<Value> = Vec::new();
    let mut courant_id = String::new();

    for (art_id, art_nom, unite_base, prix_achat, u_id, u_libelle, facteur, prix_ref, stock, taux_tva, reference)
        in lignes
    {
        let unite = json!({
            "id": u_id, "libelle": u_libelle,
            "facteur": facteur, "prix_reference": prix_ref,
        });
        if art_id != courant_id {
            courant_id = art_id.clone();
            let mut art = json!({
                "id": art_id, "nom": art_nom,
                "unite_base": unite_base, "stock": stock,
                "taux_tva_defaut": crate::coeur::tva::taux_applique(boutique, taux_tva),
                // D58 : la colonne Reference de la saisie.
                "reference": reference,
                "unites": [unite],
            });
            // Le prix d'achat est filtre ICI et non dans l'ecran : un
            // poste caisse recoit la reponse telle quelle, et un employe
            // n'a pas a connaitre la marge du patron parce qu'il sait
            // ouvrir les outils du navigateur.
            if est_patron {
                art["dernier_prix_achat"] =
                    prix_achat.map(|p| json!(p)).unwrap_or(Value::Null);
            }
            articles.push(art);
        } else if let Some(last) = articles.last_mut() {
            if let Some(unites) = last["unites"].as_array_mut() {
                unites.push(unite);
            }
        }
    }
    // D36 : la caisse doit savoir quels articles ne suivent pas leur
    // stock — ni rupture, ni decouvert a annoncer pour eux.
    let non_suivis: Vec<String> = base
        .lire_plusieurs("SELECT id FROM article WHERE gere_en_stock = 0", &[], |r| r.get::<String>(0))
        .unwrap_or_default();
    for a in articles.iter_mut() {
        let suivi = !non_suivis.iter().any(|id| a["id"] == id.as_str());
        a["gere_en_stock"] = json!(suivi);
    }
    Ok(articles)
}
