//! Gestion des dépôts — scénario « un poste, plusieurs magasins ».
//!
//! Le patron gère tous ses points de vente depuis un seul ordinateur.
//! Chaque dépôt a son stock ; les ventes, achats et pièces portent le
//! dépôt sur lequel ils ont eu lieu.
//!
//! Ce n'est PAS du multi-poste : une seule installation, une seule base.
//! Le multi-poste (chaque magasin avec son ordinateur) demande l'API
//! réseau de la v2.

use crate::utils::maintenant_iso;

/// Par magasin : la valeur de son stock et ses articles en negatif, de
/// (magasin, quantite, prix d'achat). La regle est celle du rapport et de
/// l'etat du stock (`coeur::stock::valeur`, I7).
fn valeur_par_depot(lignes: Vec<(String, f64, i64)>) -> std::collections::HashMap<String, (i64, i64)> {
    let mut par_depot = std::collections::HashMap::new();
    for (depot, quantite, prix) in lignes {
        let d: &mut (i64, i64) = par_depot.entry(depot).or_default();
        d.0 += crate::coeur::stock::valeur(quantite, prix);
        d.1 += crate::coeur::stock::en_negatif(quantite) as i64;
    }
    par_depot
}

/// Une ligne du comparatif entre magasins (D53) : le chiffre est net des
/// retours dates dans la periode sur les ventes du magasin (l'echange
/// mis a part) ; l'encaisse ne compte pas la dette eteinte par un retour ;
/// l'impaye est ce que les ventes de la periode doivent encore, vente par
/// vente (`creances::ouvertes_sur`, I4).
fn resume_d_un_depot(
    id: String,
    nom: String,
    ventes: i64,
    nb_ventes: i64,
    tout_paye: i64,
    eteint: i64,
    retours: i64,
    impaye: i64,
) -> serde_json::Value {
    use crate::coeur::calcul::{ca_net, encaisse};
    serde_json::json!({
        "depot_id":  id,
        "nom":       nom,
        "ca":        ca_net(ventes, retours),
        "retours":   retours,
        "nb_ventes": nb_ventes,
        "encaisse":  encaisse(tout_paye, eteint),
        "impaye":    impaye,
    })
}

fn impaye_du_depot(creances: &[crate::creances::Creance], depot_id: &str) -> i64 {
    creances.iter().filter(|c| c.depot_id == depot_id).map(|c| c.reste).sum()
}

// `depot`, `stock_depot`, `vente`, `mouvement_stock`, `journal` sont
// cloisonnes. La ligne de stock a zero d'un magasin neuf se pose article
// par article, en Rust.

use crate::base::{Acces, Base};
use crate::parametres;

/// Tous les dépôts, avec leur nombre d'articles et la valeur du stock.
pub fn lire_depots_detail_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let valeurs = valeur_par_depot(
        base.lire_plusieurs(
            "SELECT sd.depot_id, sd.quantite, CAST(COALESCE(a.dernier_prix_achat, 0) AS BIGINT)
             FROM stock_depot sd JOIN article a ON a.id = sd.article_id
             WHERE a.actif = 1 AND a.gere_en_stock = 1 AND sd.dossier_id = ?1",
            &parametres![dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<f64>(1)?, r.get::<i64>(2)?)),
        )
        .map_err(|e| e.0)?,
    );
    base.lire_plusieurs(
        "SELECT d.id, d.nom, d.est_defaut, d.actif,
                (SELECT COUNT(*) FROM stock_depot sd
                  JOIN article a ON a.id = sd.article_id
                  WHERE sd.depot_id = d.id AND sd.quantite > 0 AND a.actif = 1),
                (SELECT COUNT(*) FROM vente v WHERE v.depot_id = d.id),
                CAST(COALESCE((SELECT SUM(sd.quantite) FROM stock_depot sd
                  WHERE sd.depot_id = d.id AND sd.quantite > 0), 0) AS DOUBLE PRECISION),
                CAST(COALESCE((SELECT SUM(-sd.quantite) FROM stock_depot sd
                  WHERE sd.depot_id = d.id AND sd.quantite < 0), 0) AS DOUBLE PRECISION)
         FROM depot d
         WHERE d.dossier_id = ?1
         ORDER BY d.est_defaut DESC, d.nom",
        &parametres![dossier],
        |r| {
            let id = r.get::<String>(0)?;
            let (valeur, negatifs) = valeurs.get(&id).copied().unwrap_or_default();
            Ok(serde_json::json!({
                "id":            id,
                "nom":           r.get::<String>(1)?,
                "est_defaut":    r.get::<i64>(2)? != 0,
                "actif":         r.get::<i64>(3)? != 0,
                "nb_articles":   r.get::<i64>(4)?,
                "valeur_stock":  valeur,
                "nb_negatifs":   negatifs,
                "nb_ventes":     r.get::<i64>(5)?,
                "unites_stock":  r.get::<f64>(6)?,
                "unites_manque": r.get::<f64>(7)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Une ligne de stock a zero pour chaque article actif : sans elle, un
/// magasin neuf n'apparait dans aucun etat tant qu'il n'a rien recu.
fn initialiser_stock(acces: &mut impl Acces, depot_id: &str) -> Result<(), String> {
    let dossier = acces.dossier().to_string();
    let articles: Vec<String> = acces
        .lire_plusieurs("SELECT id FROM article WHERE actif = 1", &[], |r| r.get::<String>(0))
        .map_err(|e| e.0)?;
    for a in articles {
        acces
            .executer(
                "INSERT INTO stock_depot (id, article_id, depot_id, quantite, dossier_id)
                 VALUES (?1, ?2, ?3, 0, ?4)
                 ON CONFLICT (article_id, depot_id) DO NOTHING",
                &parametres![uuid::Uuid::new_v4().to_string(), a, depot_id, dossier.clone()],
            )
            .map_err(|e| e.0)?;
    }
    Ok(())
}

pub fn creer_depot_sur_base(
    base: &mut Base,
    nom: String,
    est_defaut: Option<bool>,
) -> Result<serde_json::Value, String> {
    if nom.trim().is_empty() {
        return Err("Le nom du magasin est obligatoire".to_string());
    }
    let dossier = base.dossier().to_string();
    let now = maintenant_iso();
    let id = uuid::Uuid::new_v4().to_string();
    let defaut = est_defaut.unwrap_or(false);

    let mut tx = base.transaction().map_err(|e| e.0)?;
    if defaut {
        tx.executer("UPDATE depot SET est_defaut = 0 WHERE dossier_id = ?1", &parametres![dossier.clone()])
            .map_err(|e| e.0)?;
    }
    tx.executer(
        "INSERT INTO depot (id, nom, est_defaut, actif, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1, ?2, ?3, 1, ?4, ?4, 'app', ?5)",
        &parametres![id.clone(), nom.trim(), defaut as i64, now, dossier],
    )
    .map_err(|e| e.0)?;
    initialiser_stock(&mut tx, &id)?;
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "id": id, "nom": nom.trim() }))
}

pub fn renommer_depot_sur_base(base: &mut Base, depot_id: String, nom: String) -> Result<(), String> {
    if nom.trim().is_empty() {
        return Err("Le nom du magasin est obligatoire".to_string());
    }
    let dossier = base.dossier().to_string();
    base.executer(
        "UPDATE depot SET nom = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
        &parametres![nom.trim(), maintenant_iso(), depot_id, dossier],
    )
    .map_err(|e| e.0)?;
    Ok(())
}

pub fn definir_depot_defaut_sur_base(base: &mut Base, depot_id: String) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer("UPDATE depot SET est_defaut = 0 WHERE dossier_id = ?1", &parametres![dossier.clone()])
        .map_err(|e| e.0)?;
    tx.executer(
        "UPDATE depot SET est_defaut = 1, modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
        &parametres![maintenant_iso(), depot_id, dossier],
    )
    .map_err(|e| e.0)?;
    tx.valider().map_err(|e| e.0)
}

/// Désactive un dépôt.
///
/// Par défaut, refusé s'il reste du stock — positif ou négatif : la
/// marchandise disparaîtrait des états sans avoir été ni transférée ni
/// vendue.
///
/// `force` lève ce refus. Le stock n'est alors ni déplacé ni soldé : il
/// est GELÉ tel quel dans `stock_depot`. Les écrans, qui filtrent sur
/// les dépôts actifs, cessent de l'afficher ; il réapparaît intact à la
/// réactivation. C'est le cas du magasin qu'on ferme sans avoir le temps
/// de faire le tour de ses rayons — mais le journal en garde la trace,
/// pour que personne ne découvre le trou six mois plus tard sans
/// explication.
pub fn desactiver_depot_sur_base(
    base: &mut Base,
    depot_id: String,
    force: Option<bool>,
) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let est_defaut: i64 = base
        .lire_une(
            "SELECT est_defaut FROM depot WHERE id = ?1 AND dossier_id = ?2",
            &parametres![depot_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Magasin introuvable".to_string())?;
    if est_defaut != 0 {
        return Err(
            "Impossible de désactiver le magasin par défaut. \
             Désigner un autre magasin par défaut d'abord."
                .to_string(),
        );
    }

    // Le stock NEGATIF compte autant que le positif.
    let (reste, manque): (f64, f64) = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(CASE WHEN quantite > 0 THEN quantite END), 0) AS DOUBLE PRECISION),
                    CAST(COALESCE(SUM(CASE WHEN quantite < 0 THEN -quantite END), 0) AS DOUBLE PRECISION)
             FROM stock_depot WHERE depot_id = ?1 AND dossier_id = ?2",
            &parametres![depot_id.clone(), dossier.clone()],
            |r| Ok((r.get::<f64>(0)?, r.get::<f64>(1)?)),
        )
        .map_err(|e| e.0)?
        .unwrap_or((0.0, 0.0));

    let forcer = force.unwrap_or(false);
    if !forcer && reste > 0.0 {
        return Err(format!(
            "Ce magasin contient encore {} unité(s) en stock. \
             Transférer la marchandise avant de le désactiver.",
            reste
        ));
    }
    if !forcer && manque > 0.0 {
        return Err(format!(
            "Ce magasin est à découvert de {} unité(s). Régulariser par \
             une entrée ou un ajustement avant de le désactiver.",
            manque
        ));
    }

    let now = maintenant_iso();
    base.executer(
        "UPDATE depot SET actif = 0, est_defaut = 0, modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
        &parametres![now.clone(), depot_id.clone(), dossier.clone()],
    )
    .map_err(|e| e.0)?;

    // Fermeture sur stock non vide : la trace vaut l'inventaire.
    if reste > 0.0 || manque > 0.0 {
        let auteur = crate::argent::id_utilisateur_courant_sur(base);
        let _ = base.executer(
            "INSERT INTO journal
             (id, type_evenement, entite_type, entite_id, auteur_id,
              nouveau_valeur, origine, date_evenement, dossier_id)
             VALUES (?1,'depot_desactive_avec_stock','depot',?2,?3,?4,'app',?5,?6)",
            &parametres![
                uuid::Uuid::new_v4().to_string(), depot_id, auteur,
                format!(r#"{{"stock_gele":{},"decouvert_gele":{}}}"#, reste, manque),
                now, dossier
            ],
        );
    }
    Ok(())
}

/// Remet un dépôt en service.
///
/// Indispensable depuis que la désactivation peut geler du stock : sans
/// elle, la marchandise restée dans un dépôt fermé serait inatteignable.
/// Le stock gelé réapparaît tel qu'il était, aucun mouvement n'est créé
/// — il n'a jamais bougé.
pub fn reactiver_depot_sur_base(base: &mut Base, depot_id: String) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let now = maintenant_iso();
    let modifiees = base
        .executer(
            "UPDATE depot SET actif = 1, modifie_le = ?1 WHERE id = ?2 AND actif = 0 AND dossier_id = ?3",
            &parametres![now.clone(), depot_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
    if modifiees == 0 {
        return Err("Magasin introuvable ou déjà actif".to_string());
    }
    let auteur = crate::argent::id_utilisateur_courant_sur(base);
    let _ = base.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id, origine, date_evenement, dossier_id)
         VALUES (?1,'depot_reactive','depot',?2,?3,'app',?4,?5)",
        &parametres![uuid::Uuid::new_v4().to_string(), depot_id, auteur, now, dossier],
    );
    Ok(())
}

/// Stock d'un dépôt précis — l'écran Transferts en a besoin pour
/// afficher le stock de la SOURCE et non celui du dépôt par défaut.
pub fn lire_stock_depot_sur_base(base: &mut Base, depot_id: String) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT a.id, a.nom, a.unite_base, COALESCE(sd.quantite, 0)
         FROM article a
         LEFT JOIN stock_depot sd ON sd.article_id = a.id AND sd.depot_id = ?1 AND sd.dossier_id = ?2
         WHERE a.actif = 1
         ORDER BY a.nom",
        &parametres![depot_id, dossier],
        |r| {
            Ok(serde_json::json!({
                "article_id": r.get::<String>(0)?,
                "nom":        r.get::<String>(1)?,
                "unite_base": r.get::<String>(2)?,
                "quantite":   r.get::<f64>(3)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Comparatif entre magasins — la vue que le cahier Excel appelait
/// « créance magasin » et « acompte magasin », mais fondée sur les
/// ventes réelles plutôt que sur des transferts facturés.
pub fn lire_resume_par_depot_sur_base(
    base: &mut Base,
    date_debut: Option<String>,
    date_fin: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let d1 = date_debut.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-01").to_string());
    let d2 = date_fin.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    let mut creances = crate::creances::ouvertes_sur(base)?;
    creances.retain(|c| c.jour_entre(&d1, &d2));
    base.lire_plusieurs(
        "SELECT d.id, d.nom,
                CAST(COALESCE(SUM(
                  (SELECT SUM(lv.prix_pratique * lv.quantite)
                   FROM ligne_vente lv WHERE lv.vente_id = v.id)), 0) AS BIGINT),
                COUNT(DISTINCT v.id),
                CAST(COALESCE(SUM(
                  (SELECT COALESCE(SUM(p.montant), 0)
                   FROM paiement p WHERE p.vente_id = v.id)), 0) AS BIGINT),
                CAST(COALESCE(SUM(
                  (SELECT COALESCE(SUM(p.montant), 0)
                   FROM paiement p WHERE p.vente_id = v.id AND (p.mode = ?5 OR p.origine = ?6))), 0) AS BIGINT),
                CAST(COALESCE((SELECT SUM(rt.montant_credit)
                   FROM retour rt JOIN vente vr ON vr.id = rt.vente_id
                   WHERE vr.depot_id = d.id AND vr.statut <> 'annulee'
                     AND rt.mode_resolution <> ?4
                     AND SUBSTR(rt.date_retour, 1, 10) BETWEEN ?1 AND ?2
                     AND rt.dossier_id = ?3), 0) AS BIGINT)
         FROM depot d
         LEFT JOIN vente v ON v.depot_id = d.id
              AND SUBSTR(v.date_vente, 1, 10) BETWEEN ?1 AND ?2
              AND v.statut <> 'annulee'
         WHERE d.actif = 1 AND d.dossier_id = ?3
         GROUP BY d.id, d.nom, d.est_defaut
         ORDER BY d.est_defaut DESC, d.nom",
        &parametres![
            d1,
            d2,
            dossier,
            crate::coeur::calcul::RETOUR_HORS_CA,
            crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR,
            crate::coeur::calcul::REPORT_ARGENT
        ],
        |r| {
            let id = r.get::<String>(0)?;
            let impaye = impaye_du_depot(&creances, &id);
            Ok(resume_d_un_depot(
                id,
                r.get::<String>(1)?,
                r.get::<i64>(2)?,
                r.get::<i64>(3)?,
                r.get::<i64>(4)?,
                r.get::<i64>(5)?,
                r.get::<i64>(6)?,
                impaye,
            ))
        },
    )
    .map_err(|e| e.0)
}

/// Stock d'un article dans TOUS les dépôts.
///
/// Le vendeur doit voir ce qu'il a sous la main et ce qui dort à côté.
/// Sans cette vue, il vend à l'aveugle : soit il refuse une vente qu'il
/// pouvait honorer, soit il promet une quantité qu'il n'a pas.
pub fn lire_stock_article_depots_sur_base(base: &mut Base, article_id: String) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT d.id, d.nom, d.est_defaut, COALESCE(sd.quantite, 0)
         FROM depot d
         LEFT JOIN stock_depot sd ON sd.depot_id = d.id AND sd.article_id = ?1
         WHERE d.actif = 1 AND d.dossier_id = ?2
         ORDER BY d.est_defaut DESC, d.nom",
        &parametres![article_id, dossier],
        |r| {
            Ok(serde_json::json!({
                "depot_id":   r.get::<String>(0)?,
                "nom":        r.get::<String>(1)?,
                "est_defaut": r.get::<i64>(2)? != 0,
                "quantite":   r.get::<f64>(3)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Stock de plusieurs articles dans tous les dépôts, en un appel.
///
/// Le POS charge ses articles une fois au démarrage ; interroger dépôt
/// par dépôt à chaque frappe serait intenable.
pub fn lire_stock_multi_depots_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT sd.article_id, sd.depot_id, d.nom, d.est_defaut, sd.quantite
         FROM stock_depot sd
         JOIN depot d ON d.id = sd.depot_id
         WHERE d.actif = 1 AND sd.quantite <> 0 AND sd.dossier_id = ?1",
        &parametres![dossier],
        |r| {
            Ok(serde_json::json!({
                "article_id": r.get::<String>(0)?,
                "depot_id":   r.get::<String>(1)?,
                "depot_nom":  r.get::<String>(2)?,
                "est_defaut": r.get::<i64>(3)? != 0,
                "quantite":   r.get::<f64>(4)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Historique GLOBAL des mouvements de stock.
///
/// Le journal ne montre que la journee : des le lendemain, un
/// ajustement ou un transfert devient invisible. Or c'est justement
/// l'historique qui permet de comprendre un stock faux — « qui a sorti
/// ces 12 sacs, et quand ».
///
/// Filtres tous optionnels. `limite` borne le retour : la table grossit
/// d'une ligne par vente et par article.
#[allow(clippy::too_many_arguments)]
pub fn lire_mouvements_stock_sur_base(
    base: &mut Base,
    article_id: Option<String>,
    depot_id: Option<String>,
    type_mouvement: Option<String>,
    date_debut: Option<String>,
    date_fin: Option<String>,
    limite: Option<i64>,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let lim = limite.unwrap_or(300).clamp(1, 2000);
    let vide = |o: Option<String>| o.filter(|s| !s.is_empty());
    base.lire_plusieurs(
        "SELECT ms.date_mouvement, ms.type_mouvement, a.nom, a.unite_base,
                ms.quantite_delta, d.nom, COALESCE(ms.motif, ''),
                COALESCE(u.nom, '—'),
                COALESCE(f.nom, ''),
                CAST(COALESCE(ms.prix_achat_unitaire, 0) AS BIGINT),
                COALESCE(pc_vente.numero, pc_ret.numero, pc_op.numero, pc_bon.numero, '')
         FROM mouvement_stock ms
         JOIN article a ON a.id = ms.article_id
         JOIN depot d ON d.id = ms.depot_id
         LEFT JOIN utilisateur u ON u.id = ms.auteur_id
         LEFT JOIN fournisseur f ON f.id = ms.fournisseur_id
         LEFT JOIN vente v_op ON ms.type_mouvement = 'vente' AND v_op.id = ms.operation_id
         LEFT JOIN retour ret_op ON ms.type_mouvement IN ('retour','echange') AND ret_op.id = ms.operation_id
         LEFT JOIN vente v_ret ON v_ret.id = ret_op.vente_id
         LEFT JOIN piece_commerciale pc_vente ON pc_vente.id = COALESCE(v_op.piece_id, v_ret.piece_id)
         LEFT JOIN piece_commerciale pc_ret ON ms.type_mouvement = 'retour_fournisseur' AND pc_ret.id = ms.operation_id
         LEFT JOIN piece_commerciale pc_op ON ms.type_mouvement = 'achat' AND pc_op.id = ms.operation_id
         LEFT JOIN piece_commerciale pc_bon ON ms.type_mouvement IN ('livraison','reception') AND pc_bon.id = ms.operation_id
         WHERE (CAST(?1 AS TEXT) IS NULL OR ms.article_id = ?1)
           AND (CAST(?2 AS TEXT) IS NULL OR ms.depot_id = ?2)
           AND (CAST(?3 AS TEXT) IS NULL OR ms.type_mouvement = ?3)
           AND (CAST(?4 AS TEXT) IS NULL OR SUBSTR(ms.date_mouvement, 1, 10) >= ?4)
           AND (CAST(?5 AS TEXT) IS NULL OR SUBSTR(ms.date_mouvement, 1, 10) <= ?5)
           AND ms.dossier_id = ?7
         ORDER BY ms.date_mouvement DESC
         LIMIT ?6",
        &parametres![vide(article_id), vide(depot_id), vide(type_mouvement), vide(date_debut), vide(date_fin), lim, dossier],
        |r| {
            let t: String = r.get::<String>(1)?;
            let delta: f64 = r.get::<f64>(4)?;
            Ok(serde_json::json!({
                "date":           r.get::<String>(0)?,
                "type":           t.clone(),
                "libelle":        crate::coeur::stock::libelle(&t),
                "article":        r.get::<String>(2)?,
                "unite_base":     r.get::<String>(3)?,
                "quantite":       delta.abs(),
                "entrant":        delta > 0.0,
                "depot":          r.get::<String>(5)?,
                "motif":          r.get::<String>(6)?,
                "auteur":         r.get::<String>(7)?,
                "fournisseur":    r.get::<String>(8)?,
                "prix_achat":     r.get::<i64>(9)?,
                "numero_facture": r.get::<String>(10)?,
            }))
        },
    )
    .map_err(|e| e.0)
}
