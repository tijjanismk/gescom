//! Le tableau de bord : ce que le patron regarde le matin.
//!
//! Cinq lectures, toutes en `SELECT`. Elles sont portees en bloc parce
//! que c'est l'ecran d'accueil : une caisse qui se connecte y arrive
//! avant tout le reste, et cinq erreurs `commande_inconnue` en guise de
//! bienvenue donneraient l'impression d'un logiciel casse.
//!
//! Code venu de `commandes/dashboard.rs` et `commandes/depots.rs`,
//! non recrit.

use chrono::Datelike;

const JOURS_COURTS: [&str; 7] = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];
const MOIS_COURTS: [&str; 12] = [
    "Jan", "Fév", "Mar", "Avr", "Mai", "Juin",
    "Juil", "Août", "Sep", "Oct", "Nov", "Déc",
];

// Le chiffre d'affaires est NET des retours : les ventes de la periode
// moins les retours dates dans la periode (`coeur::calcul::ca_net`),
// l'echange mis a part (`RETOUR_HORS_CA`). Le retour se filtre comme la
// vente qu'il rend : meme magasin, vente non annulee — une vente annulee
// est deja sortie du chiffre, la deduire encore la compterait deux fois.

/// Un classement par chiffre NET : (ligne, brut, retours) -> la ligne
/// avec son `ca` net, les dix premiers. Le tri se fait apres la
/// deduction — trier sur le brut puis couper a dix ecarterait un client
/// dont les retours font tomber un autre sous lui.
/// Sert aussi aux tops des rapports (`rapports.rs`).
pub(crate) fn classer_par_ca_net(mut lignes: Vec<(serde_json::Value, i64, i64)>, garder: usize) -> Vec<serde_json::Value> {
    for (l, brut, retours) in lignes.iter_mut() {
        l["ca"] = serde_json::json!(crate::coeur::calcul::ca_net(*brut, *retours));
    }
    lignes.sort_by(|a, b| b.0["ca"].as_i64().cmp(&a.0["ca"].as_i64()));
    lignes.into_iter().take(garder).map(|(l, _, _)| l).collect()
}

/// Le total et le nombre des creances d'un magasin ; `None` : de tous.
fn creances_du_magasin(creances: &[crate::creances::Creance], dep: &Option<String>) -> (i64, i64) {
    creances
        .iter()
        .filter(|c| dep.as_ref().is_none_or(|d| *d == c.depot_id))
        .fold((0, 0), |(total, nb), c| (total + c.reste, nb + 1))
}

// =====================================================================
//  LE TABLEAU DE BORD
// =====================================================================
//
// - **Les dates** sont stockees en texte ISO (`2026-09-11T14:05:00.000`),
//   ce qui permet de les decouper avec `SUBSTR` — que les deux moteurs
//   ont — et de ranger les ventes dans leurs cases en Rust plutot qu'en
//   SQL. « Aujourd'hui » se calcule ici et se passe en parametre.
// - **Les sommes.** PostgreSQL rend `NUMERIC` pour `SUM(bigint)`, que
//   `i64` ne sait pas lire : chaque somme est enveloppee dans
//   `CAST(... AS BIGINT)`, que SQLite accepte aussi.
// - **Le cloisonnement.** Chaque requete filtre sur `dossier_id` : un
//   tableau de bord qui additionne les ventes d'une autre societe rend
//   des chiffres plausibles, et c'est bien le probleme.

use crate::base::{Base, Valeur};
use crate::parametres;

/// Une somme ou un compte, ou 0 quand la requete ne rend rien.
///
/// L'erreur REMONTE. Sur deux moteurs, un 0 silencieux cache exactement ce qu'on
/// cherche : une somme rendue dans un type illisible, une fonction
/// absente. Un tableau de bord qui dit « erreur » vaut mieux qu'un
/// tableau de bord qui dit « aucune vente ».
fn somme(base: &mut Base, sql: &str, params: &[Valeur]) -> Result<i64, String> {
    Ok(base.lire_une(sql, params, |r| r.get::<i64>(0)).map_err(|e| e.0)?.unwrap_or(0))
}

/// La valeur des retours dates entre deux bornes (fin exclue,
/// facultative), filtres comme la vente qu'ils rendent : meme magasin,
/// vente non annulee ; l'echange a part (`RETOUR_HORS_CA`).
fn retours_entre(
    base: &mut Base,
    dossier: &str,
    debut: &str,
    fin: Option<&str>,
    dep: &Option<String>,
) -> Result<i64, String> {
    somme(
        base,
        "SELECT CAST(COALESCE(SUM(rt.montant_credit), 0) AS BIGINT)
         FROM retour rt
         JOIN vente v ON v.id = rt.vente_id
         WHERE rt.date_retour >= ?1
           AND (CAST(?2 AS TEXT) IS NULL OR rt.date_retour < ?2)
           AND v.statut != 'annulee'
           AND rt.mode_resolution <> ?5
           AND (CAST(?3 AS TEXT) IS NULL OR v.depot_id = ?3)
           AND rt.dossier_id = ?4",
        &parametres![debut, fin, dep.clone(), dossier, crate::coeur::calcul::RETOUR_HORS_CA],
    )
}

/// Le chiffre d'affaires NET et le nombre de ventes entre deux bornes :
/// les ventes de la periode moins les retours dates dans la periode
/// (`coeur::calcul::ca_net`).
///
/// Une seule requete pour les quatre periodes du resume : la borne de
/// fin est facultative, et `dep` a NULL veut dire tous les magasins.
fn ca_entre(
    base: &mut Base,
    dossier: &str,
    debut: &str,
    fin: Option<&str>,
    dep: &Option<String>,
) -> Result<(i64, i64), String> {
    let retours = retours_entre(base, dossier, debut, fin, dep)?;
    let (brut, nb) = base
        .lire_une(
        "SELECT
            CAST(COALESCE(SUM(
                (SELECT COALESCE(SUM(prix_pratique * quantite), 0)
                 FROM ligne_vente WHERE vente_id = v.id)
            ), 0) AS BIGINT),
            COUNT(*)
         FROM vente v
         WHERE v.date_vente >= ?1
           AND (CAST(?2 AS TEXT) IS NULL OR v.date_vente < ?2)
           AND v.statut != 'annulee'
           AND (CAST(?3 AS TEXT) IS NULL OR v.depot_id = ?3)
           AND v.dossier_id = ?4",
            &parametres![debut, fin, dep.clone(), dossier],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
        )
        .map_err(|e| e.0)?
        .unwrap_or((0, 0));
    Ok((crate::coeur::calcul::ca_net(brut, retours), nb))
}

pub fn lire_resume_dashboard_sur(
    base: &mut Base,
    // Depot actif. None ou vide = tous les depots (vue consolidee).
    depot_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let dep: Option<String> = depot_id.filter(|d| !d.is_empty());

    let now = chrono::Local::now();
    let aujourd_hui = now.format("%Y-%m-%d").to_string();
    let debut_jour = now.format("%Y-%m-%dT00:00:00").to_string();
    let debut_semaine = {
        let lundi = now - chrono::Duration::days(now.weekday().num_days_from_monday() as i64);
        lundi.format("%Y-%m-%dT00:00:00").to_string()
    };
    let debut_mois = now.format("%Y-%m-01T00:00:00").to_string();
    let debut_mois_prec = if now.month() == 1 {
        format!("{}-12-01T00:00:00", now.year() - 1)
    } else {
        format!("{}-{:02}-01T00:00:00", now.year(), now.month() - 1)
    };

    let (ca_jour, nb_ventes_jour) = ca_entre(base, &dossier, &debut_jour, None, &dep)?;
    let (ca_semaine, _) = ca_entre(base, &dossier, &debut_semaine, None, &dep)?;
    let (ca_mois, nb_ventes_mois) = ca_entre(base, &dossier, &debut_mois, None, &dep)?;
    let (ca_mois_precedent, _) =
        ca_entre(base, &dossier, &debut_mois_prec, Some(&debut_mois), &dep)?;

    // Creances : celles de l'etat des creances (I4), du magasin affiche.
    let (total_creances, nb_creances_ouvertes) = creances_du_magasin(&crate::creances::ouvertes_sur(base)?, &dep);

    // Creances en retard : factures dont l'echeance est depassee.
    // `date_echeance` est un jour (`AAAA-MM-JJ`) ou un instant ISO :
    // les dix premiers caracteres suffisent a le comparer a aujourd'hui.
    // Meme regle que la liste des pieces : soldee ou perdue, elle n'attend rien.
    let nb_creances_en_retard = somme(
        base,
        "SELECT COUNT(*) FROM piece_commerciale
         WHERE type_piece = 'facture'
           AND statut IN ('brouillon','emis')
           AND date_echeance IS NOT NULL
           AND SUBSTR(date_echeance, 1, 10) < ?1
           AND NOT EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = piece_commerciale.id
                             AND v.dossier_id = ?2 AND v.statut IN ('irrecouvrable', 'payee'))
           AND dossier_id = ?2",
        &parametres![aujourd_hui, dossier.clone()],
    )?;

    let total_avoirs_ouverts = somme(
        base,
        "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
         FROM avoir WHERE statut = 'ouvert' AND dossier_id = ?1",
        &parametres![dossier.clone()],
    )?;

    // Stock — compte par ARTICLE : creer
    // un magasin insere une ligne a 0 pour chaque article, et compter
    // les lignes doublait les ruptures le jour de l'ouverture.
    // D45 : lu avant les comptes, qui empruntent la base.
    let seuil_defaut = crate::assistant::seuil_defaut_sur(base);
    let stock_ruptures = somme(
        base,
        "SELECT COUNT(*) FROM (
           SELECT sd.article_id
           FROM stock_depot sd
           JOIN article a ON a.id = sd.article_id
           JOIN depot d ON d.id = sd.depot_id AND d.actif = 1
           WHERE a.actif = 1 AND a.gere_en_stock = 1
             AND (CAST(?1 AS TEXT) IS NULL OR sd.depot_id = ?1)
             AND sd.dossier_id = ?2
           GROUP BY sd.article_id
           HAVING SUM(sd.quantite) <= 0
         ) ruptures",
        &parametres![dep.clone(), dossier.clone()],
    )?;

    let stock_alertes = somme(
        base,
        "SELECT COUNT(*) FROM (
           SELECT sd.article_id
           FROM stock_depot sd
           JOIN article a ON a.id = sd.article_id
           JOIN depot d ON d.id = sd.depot_id AND d.actif = 1
           WHERE a.actif = 1 AND a.gere_en_stock = 1
             AND (CAST(?1 AS TEXT) IS NULL OR sd.depot_id = ?1)
             AND sd.dossier_id = ?2
           GROUP BY sd.article_id
           HAVING SUM(sd.quantite) > 0
              AND SUM(sd.quantite) < COALESCE(MAX(a.seuil_alerte), ?3)
         ) alertes",
        // D45 : le seuil de l'article, sinon celui du dossier.
        &parametres![dep.clone(), dossier.clone(), seuil_defaut],
    )?;

    // Caisse : les chiffres de l'ecran Caisse, pas une somme a part — celle
    // d'ici additionnait les billets et Orange Money (D2).
    let caisse = crate::caisse::lire_resume_caisse_sur(base)?;

    let factures_brouillon = somme(
        base,
        "SELECT COUNT(*) FROM piece_commerciale
         WHERE type_piece = 'facture' AND statut = 'brouillon' AND dossier_id = ?1",
        &parametres![dossier.clone()],
    )?;

    let commandes_en_attente = somme(
        base,
        "SELECT COUNT(*) FROM piece_commerciale
         WHERE type_piece = 'commande_client'
           AND statut NOT IN ('transfere','annule')
           AND dossier_id = ?1",
        &parametres![dossier],
    )?;

    Ok(serde_json::json!({
        "ca_jour":               ca_jour,
        "ca_semaine":            ca_semaine,
        "ca_mois":               ca_mois,
        "ca_mois_precedent":     ca_mois_precedent,
        "nb_ventes_jour":        nb_ventes_jour,
        "nb_ventes_mois":        nb_ventes_mois,
        "total_creances":        total_creances,
        "nb_creances_ouvertes":  nb_creances_ouvertes,
        "nb_creances_en_retard": nb_creances_en_retard,
        "total_avoirs_ouverts":  total_avoirs_ouverts,
        "stock_ruptures":        stock_ruptures,
        "stock_alertes":         stock_alertes,
        // Les billets du tiroir, et ce qui est entre autrement.
        "caisse_solde":          caisse["solde_theorique"],
        "caisse_hors_tiroir":    caisse["hors_tiroir"],
        "caisse_session_ouverte":caisse["statut"] == "ouverte",
        "factures_brouillon":    factures_brouillon,
        "commandes_en_attente":  commandes_en_attente,
    }))
}

/// La periode d'une courbe : ses bornes, et le nombre de cases.
struct Periode {
    nom: &'static str,
    debut: String,
    fin: String,
    nb_cases: usize,
}

fn periode_de(p: &str, maintenant: chrono::DateTime<chrono::Local>) -> Periode {
    match p {
        "semaine" => Periode {
            nom: "semaine",
            debut: (maintenant - chrono::Duration::days(6))
                .format("%Y-%m-%dT00:00:00")
                .to_string(),
            fin: maintenant.format("%Y-%m-%dT23:59:59").to_string(),
            nb_cases: 7,
        },
        "mois" => Periode {
            nom: "mois",
            debut: maintenant.format("%Y-%m-01T00:00:00").to_string(),
            fin: maintenant.format("%Y-%m-%dT23:59:59").to_string(),
            nb_cases: 5,
        },
        "annee" => Periode {
            nom: "annee",
            debut: maintenant.format("%Y-01-01T00:00:00").to_string(),
            fin: maintenant.format("%Y-12-31T23:59:59").to_string(),
            nb_cases: 12,
        },
        _ => Periode {
            nom: "jour",
            debut: maintenant.format("%Y-%m-%dT00:00:00").to_string(),
            fin: maintenant.format("%Y-%m-%dT23:59:59").to_string(),
            nb_cases: 24,
        },
    }
}

/// La case d'une heure de vente (`AAAA-MM-JJTHH`) dans sa periode.
///
/// C'est le travail que `julianday`/`strftime` faisaient en SQL. Ici,
/// en Rust, il est le meme sur les deux moteurs — et testable sans
/// base. Rend `None` pour une cle mal formee ou hors fenetre.
pub fn case_de(periode: &str, debut: &str, cle: &str) -> Option<usize> {
    if cle.len() < 13 {
        return None;
    }
    let nombre = |de: usize, a: usize| cle.get(de..a)?.parse::<i64>().ok();
    let idx = match periode {
        "semaine" => {
            let jour = chrono::NaiveDate::parse_from_str(cle.get(..10)?, "%Y-%m-%d").ok()?;
            let origine = chrono::NaiveDate::parse_from_str(debut.get(..10)?, "%Y-%m-%d").ok()?;
            (jour - origine).num_days()
        }
        "mois" => (nombre(8, 10)? - 1) / 7,
        "annee" => nombre(5, 7)? - 1,
        _ => nombre(11, 13)?,
    };
    usize::try_from(idx).ok()
}

pub fn lire_ventes_periode_sur(
    base: &mut Base,
    periode: Option<String>,
    depot_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let dep: Option<String> = depot_id.filter(|d| !d.is_empty());
    let maintenant = chrono::Local::now();
    let per = periode_de(periode.as_deref().unwrap_or("jour"), maintenant);
    let p = per.nom;

    // Une ligne par heure de vente ; le rangement en cases se fait
    // ensuite, en Rust (voir `case_de`).
    let heures: Vec<(String, i64, i64)> = base
        .lire_plusieurs(
            "SELECT SUBSTR(v.date_vente, 1, 13) AS heure,
                    CAST(COALESCE(SUM(
                        (SELECT COALESCE(SUM(prix_pratique * quantite), 0)
                         FROM ligne_vente WHERE vente_id = v.id)
                    ), 0) AS BIGINT) AS total,
                    COUNT(*) AS nb
             FROM vente v
             WHERE v.date_vente >= ?1 AND v.date_vente <= ?2
               AND v.statut != 'annulee'
               AND (CAST(?3 AS TEXT) IS NULL OR v.depot_id = ?3)
               AND v.dossier_id = ?4
             GROUP BY SUBSTR(v.date_vente, 1, 13)",
            &parametres![per.debut.clone(), per.fin.clone(), dep.clone(), dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?, r.get::<i64>(2)?)),
        )
        .map_err(|e| e.0)?;

    // Les retours de la periode, par heure du RETOUR : ils se deduisent
    // de la case ou ils ont eu lieu, pas de celle de la vente rendue.
    let retours: Vec<(String, i64)> = base
        .lire_plusieurs(
            "SELECT SUBSTR(rt.date_retour, 1, 13),
                    CAST(COALESCE(SUM(rt.montant_credit), 0) AS BIGINT)
             FROM retour rt
             JOIN vente v ON v.id = rt.vente_id
             WHERE rt.date_retour >= ?1 AND rt.date_retour <= ?2
               AND v.statut != 'annulee'
               AND rt.mode_resolution <> ?5
               AND (CAST(?3 AS TEXT) IS NULL OR v.depot_id = ?3)
               AND rt.dossier_id = ?4
             GROUP BY SUBSTR(rt.date_retour, 1, 13)",
            &parametres![per.debut.clone(), per.fin.clone(), dep, dossier, crate::coeur::calcul::RETOUR_HORS_CA],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
        )
        .map_err(|e| e.0)?;

    let mut cases: Vec<(i64, i64)> = vec![(0, 0); per.nb_cases];
    for (heure, montant, nb) in heures {
        if let Some(i) = case_de(p, &per.debut, &heure) {
            if i < per.nb_cases {
                cases[i].0 += montant;
                cases[i].1 += nb;
            }
        }
    }
    for (heure, montant) in retours {
        if let Some(i) = case_de(p, &per.debut, &heure) {
            if i < per.nb_cases {
                cases[i].0 = crate::coeur::calcul::ca_net(cases[i].0, montant);
            }
        }
    }

    // Libelles, et bornes d'affichage.
    // Une boutique n'ouvre pas a minuit : on part de 6h, sauf si une
    // vente a eu lieu avant — auquel cas la masquer serait mentir.
    let de = if p == "jour" && cases[..6].iter().all(|(m, n)| *m == 0 && *n == 0) {
        6
    } else {
        0
    };

    let points: Vec<serde_json::Value> = (de..per.nb_cases)
        .map(|i| {
            let (montant, nb) = cases[i];
            let label = match p {
                "semaine" => {
                    let d = maintenant - chrono::Duration::days((6 - i) as i64);
                    JOURS_COURTS[d.weekday().num_days_from_monday() as usize].to_string()
                }
                "mois" => format!("S{}", i + 1),
                "annee" => MOIS_COURTS[i].to_string(),
                _ => format!("{}h", i),
            };
            serde_json::json!({ "label": label, "montant": montant, "nb": nb })
        })
        .collect();

    let total: i64 = points.iter().filter_map(|p| p["montant"].as_i64()).sum();
    let nb_total: i64 = points.iter().filter_map(|p| p["nb"].as_i64()).sum();

    Ok(serde_json::json!({
        "points":   points,
        "total":    total,
        "nb":       nb_total,
        "periode":  p,
    }))
}

pub fn lire_top_clients_sur(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let debut_mois = chrono::Local::now().format("%Y-%m-01T00:00:00").to_string();

    // Les retours du mois par client de la vente rendue, puis le
    // classement sur le chiffre net (`classer_par_ca_net`).
    let lignes = base
        .lire_plusieurs(
            "SELECT c.nom, c.code,
                    CAST(COALESCE(SUM(
                        (SELECT COALESCE(SUM(prix_pratique * quantite), 0)
                         FROM ligne_vente WHERE vente_id = v.id)
                    ), 0) AS BIGINT) AS ca,
                    COUNT(v.id) AS nb_ventes,
                    CAST(COALESCE((SELECT SUM(rt.montant_credit) FROM retour rt
                                   JOIN vente vr ON vr.id = rt.vente_id
                                   WHERE vr.client_id = c.id AND rt.date_retour >= ?1
                                     AND vr.statut != 'annulee'
                                     AND rt.mode_resolution <> ?3
                                     AND rt.dossier_id = ?2), 0) AS BIGINT)
             FROM vente v
             JOIN client c ON c.id = v.client_id
             WHERE v.date_vente >= ?1 AND v.statut != 'annulee'
               AND c.est_generique = 0
               AND v.dossier_id = ?2
             GROUP BY c.id, c.nom, c.code",
            &parametres![debut_mois, dossier, crate::coeur::calcul::RETOUR_HORS_CA],
            |r| {
                Ok((
                    serde_json::json!({
                        "nom":       r.get::<String>(0)?,
                        "code":      r.get::<String>(1)?,
                        "nb_ventes": r.get::<i64>(3)?,
                    }),
                    r.get::<i64>(2)?,
                    r.get::<i64>(4)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    Ok(classer_par_ca_net(lignes, 10))
}

pub fn lire_top_articles_sur(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let debut_mois = chrono::Local::now().format("%Y-%m-01T00:00:00").to_string();

    // `article` n'est pas cloisonne (c'est une chose, pas une
    // relation) ; ce sont les ventes qui le sont. Les retours du mois
    // se deduisent par article rendu : montant ET quantite, celle-ci dans
    // l'unite de base (D3).
    let lignes = base
        .lire_plusieurs(
            "SELECT a.nom, a.unite_base,
                    CAST(COALESCE(SUM(lv.quantite * lv.prix_pratique), 0) AS BIGINT) AS ca,
                    CAST(COALESCE(SUM(lv.quantite * COALESCE(u.facteur, 1.0)), 0) AS DOUBLE PRECISION) AS qte_vendue,
                    CAST(COALESCE((SELECT SUM(rt.montant_credit) FROM retour rt
                                   JOIN vente vr ON vr.id = rt.vente_id
                                   WHERE rt.article_id = a.id AND rt.date_retour >= ?1
                                     AND vr.statut != 'annulee'
                                     AND rt.mode_resolution <> ?3
                                     AND rt.dossier_id = ?2), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(rt.quantite * COALESCE(ur.facteur, 1.0)) FROM retour rt
                                   JOIN vente vr ON vr.id = rt.vente_id
                                   LEFT JOIN unite_vente ur ON ur.id = rt.unite_vente_id
                                   WHERE rt.article_id = a.id AND rt.date_retour >= ?1
                                     AND vr.statut != 'annulee'
                                     AND rt.mode_resolution <> ?3
                                     AND rt.dossier_id = ?2), 0) AS DOUBLE PRECISION)
             FROM ligne_vente lv
             JOIN article a ON a.id = lv.article_id
             JOIN vente v ON v.id = lv.vente_id
             LEFT JOIN unite_vente u ON u.id = lv.unite_vente_id
             WHERE v.date_vente >= ?1 AND v.statut != 'annulee'
               AND v.dossier_id = ?2
             GROUP BY a.id, a.nom, a.unite_base",
            &parametres![debut_mois, dossier, crate::coeur::calcul::RETOUR_HORS_CA],
            |r| {
                Ok((
                    serde_json::json!({
                        "nom":        r.get::<String>(0)?,
                        "unite":      r.get::<String>(1)?,
                        "qte_vendue": r.get::<f64>(3)? - r.get::<f64>(5)?,
                    }),
                    r.get::<i64>(2)?,
                    r.get::<i64>(4)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    Ok(classer_par_ca_net(lignes, 10))
}

pub fn lire_ventes_a_decouvert_sur(
    base: &mut Base,
    date_debut: Option<String>,
    date_fin: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let d1 = date_debut.filter(|s| !s.is_empty());
    let d2 = date_fin.filter(|s| !s.is_empty());

    let lignes: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT a.nom, a.unite_base, lv.quantite, v.date_vente,
                    COALESCE(c.nom, '—'), COALESCE(d.nom, '—')
             FROM ligne_vente lv
             JOIN vente v ON v.id = lv.vente_id
             JOIN article a ON a.id = lv.article_id
             LEFT JOIN client c ON c.id = v.client_id
             LEFT JOIN depot d ON d.id = lv.depot_source_id
             WHERE lv.vente_a_decouvert = 1
               AND v.statut <> 'annulee'
               AND (CAST(?1 AS TEXT) IS NULL OR SUBSTR(v.date_vente, 1, 10) >= ?1)
               AND (CAST(?2 AS TEXT) IS NULL OR SUBSTR(v.date_vente, 1, 10) <= ?2)
               AND v.dossier_id = ?3
             ORDER BY v.date_vente DESC
             LIMIT 200",
            &parametres![d1, d2, dossier],
            |r| {
                Ok(serde_json::json!({
                    "article":    r.get::<String>(0)?,
                    "unite_base": r.get::<String>(1)?,
                    "quantite":   r.get::<f64>(2)?,
                    "date":       r.get::<String>(3)?,
                    "client":     r.get::<String>(4)?,
                    "depot":      r.get::<String>(5)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "nb":     lignes.len(),
        "lignes": lignes,
    }))
}

#[cfg(test)]
mod tests {
    use super::case_de;

    #[test]
    fn une_heure_tombe_dans_sa_case_du_jour() {
        assert_eq!(case_de("jour", "2026-09-11T00:00:00", "2026-09-11T14"), Some(14));
        assert_eq!(case_de("jour", "2026-09-11T00:00:00", "2026-09-11T00"), Some(0));
    }

    #[test]
    fn la_semaine_compte_les_jours_depuis_le_debut_de_la_fenetre() {
        let debut = "2026-09-05T00:00:00";
        assert_eq!(case_de("semaine", debut, "2026-09-05T09"), Some(0));
        assert_eq!(case_de("semaine", debut, "2026-09-11T23"), Some(6));
    }

    #[test]
    fn le_mois_se_range_par_tranche_de_sept_jours() {
        assert_eq!(case_de("mois", "2026-09-01T00:00:00", "2026-09-01T10"), Some(0));
        assert_eq!(case_de("mois", "2026-09-01T00:00:00", "2026-09-07T10"), Some(0));
        assert_eq!(case_de("mois", "2026-09-01T00:00:00", "2026-09-08T10"), Some(1));
        assert_eq!(case_de("mois", "2026-09-01T00:00:00", "2026-09-30T10"), Some(4));
    }

    #[test]
    fn l_annee_se_range_par_mois() {
        assert_eq!(case_de("annee", "2026-01-01T00:00:00", "2026-01-03T10"), Some(0));
        assert_eq!(case_de("annee", "2026-01-01T00:00:00", "2026-12-25T10"), Some(11));
    }

    #[test]
    fn une_cle_tronquee_ou_anterieure_ne_tombe_nulle_part() {
        assert_eq!(case_de("jour", "2026-09-11T00:00:00", "2026-09"), None);
        // Un jour AVANT le debut de la fenetre : index negatif, ecarte.
        assert_eq!(case_de("semaine", "2026-09-05T00:00:00", "2026-09-01T10"), None);
    }
}
