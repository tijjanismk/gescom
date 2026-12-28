//! Les retours et les avoirs.
//!
//! Trois modes (§6 module-facturation-stock.md) :
//!   - remboursement  : sortie de caisse, stock remonte
//!   - echange        : l'article rendu revient comme dans un retour, et
//!                      l'article pris est une VENTE, avec sa facture (D75).
//!                      La valeur rendue la paie ; plus cher, le client
//!                      complète ; moins cher, le reste lui revient
//!   - avoir_conserve : avoir créé, stock remonte, pas de caisse

use crate::utils::maintenant_iso;

// =====================================================================
//  ENREGISTRER UN RETOUR
// =====================================================================

/// Le statut de la vente rendue. `None` : elle n'est pas de ce dossier —
/// la lecture de sa ligne le dira.
fn statut_de_la_vente_sur(acces: &mut impl Acces, vente_id: &str) -> Result<Option<String>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT statut FROM vente WHERE id = ?1 AND dossier_id = ?2",
            &parametres![vente_id, dossier],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)
}

/// Le retour est-il permis sur cette vente ? Lu DANS la transaction.
fn exiger_retournable_sur(tx: &mut impl Acces, vente_id: &str) -> Result<(), String> {
    match statut_de_la_vente_sur(tx, vente_id)? {
        Some(s) => crate::coeur::etats::retourner(&s),
        None => Ok(()),
    }
}

// =====================================================================
//  LES RETOURS
// =====================================================================
//
// `enregistrer_retour_sur_base` est le morceau qui compte : trois modes,
// deux gardes, et de l'argent qui sort du tiroir. Les aides (sortie de
// caisse, avoir) prennent un `impl Acces` pour servir dans la
// transaction.

use crate::argent::{id_utilisateur_courant_sur, reserver_numero_sur};
use crate::base::{Acces, Base};
use crate::coeur::calcul::{ECHANGE_VENDU, REPORT_ARGENT, REPORT_AVOIR, REPRIS_ARGENT, REPRIS_AVOIR};
use crate::parametres;

pub fn lire_ventes_recentes_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();

    type VenteLue = (String, String, String, String, String, String, Option<String>, i64);
    let ventes_base: Vec<VenteLue> = base
        .lire_plusieurs(
            "SELECT v.id, v.date_vente, v.statut, v.client_id,
                    c.nom, c.code, f.numero, c.est_generique
             FROM vente v
             JOIN client c ON c.id = v.client_id
             LEFT JOIN piece_commerciale f ON f.id = v.piece_id
             WHERE v.dossier_id = ?1
             ORDER BY v.date_vente DESC
             LIMIT 50",
            &parametres![dossier.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<String>(3)?,
                    r.get::<String>(4)?,
                    r.get::<String>(5)?,
                    r.get::<Option<String>>(6)?,
                    r.get::<i64>(7)?,
                ))
            },
        )
        .map_err(|e| e.0)?;

    let mut ventes = Vec::with_capacity(ventes_base.len());
    for (id, date_vente, statut, client_id, client_nom, client_code, numero_facture, generique) in ventes_base {
        // `deja_retourne` : la fenetre de retour propose ce qui reste, et
        // grise un article tout revenu (pas deux fois).
        let lignes: Vec<serde_json::Value> = base
            .lire_plusieurs(
                "SELECT lv.id, lv.article_id, a.nom, lv.unite_vente_id,
                        u.libelle, lv.depot_source_id,
                        lv.quantite, lv.prix_pratique,
                        CAST(lv.prix_pratique * lv.quantite AS BIGINT),
                        CAST(COALESCE((SELECT SUM(rt.quantite) FROM retour rt
                                       WHERE rt.ligne_vente_id = lv.id), 0) AS DOUBLE PRECISION)
                 FROM ligne_vente lv
                 JOIN article a ON a.id = lv.article_id
                 JOIN unite_vente u ON u.id = lv.unite_vente_id
                 WHERE lv.vente_id = ?1 AND lv.dossier_id = ?2",
                &parametres![id.clone(), dossier.clone()],
                |r| {
                    Ok(serde_json::json!({
                        "id":              r.get::<String>(0)?,
                        "article_id":      r.get::<String>(1)?,
                        "article_nom":     r.get::<String>(2)?,
                        "unite_vente_id":  r.get::<String>(3)?,
                        "unite_libelle":   r.get::<String>(4)?,
                        "depot_source_id": r.get::<String>(5)?,
                        "quantite":        r.get::<f64>(6)?,
                        "prix_pratique":   r.get::<i64>(7)?,
                        "montant":         r.get::<i64>(8)?,
                        "deja_retourne":   r.get::<f64>(9)?,
                    }))
                },
            )
            .map_err(|e| e.0)?;

        let total: i64 = lignes.iter().filter_map(|l| l["montant"].as_i64()).sum();
        ventes.push(serde_json::json!({
            "id":             id,
            "date_vente":     date_vente,
            "statut":         statut,
            "client_id":      client_id,
            "client_nom":     client_nom,
            "client_code":    client_code,
            // Le « Comptant » et les fiches de passage (D35, D40) : pas d'avoir.
            "client_generique": generique != 0,
            "numero_facture": numero_facture,
            "total":          total,
            "lignes":         lignes,
        }));
    }
    Ok(ventes)
}

/// D'ou vient la valeur qui a paye une vente nee d'un echange (D75).
struct Report {
    /// La vente de l'article rendu, et son statut.
    premiere: String,
    statut: String,
    retour_id: String,
    /// Ce qui a ete reporte, moins ce qui en a ete repris.
    argent: i64,
    avoir: i64,
}

fn report_sur(acces: &mut impl Acces, vente_id: &str) -> Result<Option<Report>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT v.id, v.statut, MIN(rt.id),
                    CAST(SUM(CASE a.origine WHEN ?3 THEN a.montant WHEN ?5 THEN -a.montant ELSE 0 END) AS BIGINT),
                    CAST(SUM(CASE a.origine WHEN ?4 THEN a.montant WHEN ?6 THEN -a.montant ELSE 0 END) AS BIGINT)
             FROM avoir a
             JOIN retour rt ON rt.id = a.retour_id
             JOIN vente v ON v.id = rt.vente_id
             WHERE a.vente_utilisation_id = ?1 AND a.origine IN (?3, ?4, ?5, ?6) AND a.dossier_id = ?2
             GROUP BY v.id, v.statut",
            &parametres![vente_id, dossier, REPORT_ARGENT, REPORT_AVOIR, REPRIS_ARGENT, REPRIS_AVOIR],
            |r| {
                Ok(Report {
                    premiere: r.get::<String>(0)?,
                    statut: r.get::<String>(1)?,
                    retour_id: r.get::<String>(2)?,
                    argent: r.get::<i64>(3)?,
                    avoir: r.get::<i64>(4)?,
                })
            },
        )
        .map_err(|e| e.0)
}

/// Autant d'echanges a la suite qu'on veut ; mais une base modifiee a la
/// main pourrait contenir un cycle.
const ECHANGES_SUIVIS: usize = 50;

/// L'argent d'une vente : ce qui a ete verse, sous quelle forme, et ce
/// que ses retours ont deja rendu.
///
/// D75 : la valeur d'un article rendu en echange sort de sa vente et entre
/// sur celle de l'article pris. Elle y paie comme un avoir, mais sa part
/// payee en argent reste de l'argent : rendre l'article pris la rend en
/// especes — tant que la premiere vente l'a vraiment recue.
pub(crate) fn versements_sur(acces: &mut impl Acces, vente_id: &str) -> Result<crate::coeur::annulations::Versements, String> {
    versements_suivis(acces, vente_id, 0)
}

fn versements_suivis(acces: &mut impl Acces, vente_id: &str, rang: usize) -> Result<crate::coeur::annulations::Versements, String> {
    let (argent, avoir) = match report_sur(acces, vente_id)? {
        Some(r) if rang < ECHANGES_SUIVIS => {
            let avant = versements_suivis(acces, &r.premiere, rang + 1)?;
            crate::coeur::calcul::report_effectif(r.argent, r.avoir, avant.plafond_especes(), avant.plafond_total())
        }
        _ => (0, 0),
    };
    let dossier = acces.dossier().to_string();
    let p = parametres![vente_id, dossier.clone()];
    Ok(crate::coeur::annulations::Versements {
        total: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS BIGINT)
             FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
            &p,
        )?,
        paye: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement WHERE vente_id = ?1 AND dossier_id = ?2",
            &p,
        )?,
        verse: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement
             WHERE vente_id = ?1 AND mode NOT IN ('retour', 'avoir') AND dossier_id = ?2",
            &p,
        )? + argent,
        verse_avoir: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement
             WHERE vente_id = ?1 AND mode = 'avoir' AND COALESCE(origine, '') <> ?3 AND dossier_id = ?2",
            &parametres![vente_id, dossier.clone(), REPORT_ARGENT],
        )? + avoir,
        rembourse: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(mc.montant), 0) AS BIGINT)
             FROM mouvement_caisse mc
             WHERE mc.motif IN ('remboursement','remboursement_reliquat')
               AND mc.dossier_id = ?2
               AND mc.operation_id IN (SELECT id FROM retour WHERE vente_id = ?1)",
            &p,
        )? + montant(
            acces,
            "SELECT CAST(COALESCE(SUM(CASE a.origine WHEN ?3 THEN a.montant WHEN ?4 THEN -a.montant ELSE 0 END), 0) AS BIGINT)
             FROM avoir a
             WHERE a.dossier_id = ?2
               AND a.retour_id IN (SELECT id FROM retour WHERE vente_id = ?1)",
            &parametres![vente_id, dossier.clone(), REPORT_ARGENT, REPRIS_ARGENT],
        )?,
        avoirs_rendus: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(CASE WHEN a.origine IN (?3, ?4) THEN 0
                                           WHEN a.origine = ?5 THEN -a.montant ELSE a.montant END), 0) AS BIGINT)
             FROM avoir a
             WHERE a.dossier_id = ?2
               AND a.retour_id IN (SELECT id FROM retour WHERE vente_id = ?1)",
            &parametres![vente_id, dossier.clone(), REPORT_ARGENT, REPRIS_ARGENT, REPRIS_AVOIR],
        )?,
    })
}

/// Un retour ou un echange eteint `part` de la dette : un paiement
/// `retour`, sans argent, et le statut qui suit. Le residu (D41) se solde
/// une fois tout le geste ecrit, par l'appelant.
///
/// `origine` : celle du paiement (`retour`, ou `REPORT_ARGENT` quand aucune
/// marchandise ne revient avec lui).
fn eteindre_dette_sur(
    tx: &mut impl Acces, vente_id: &str, part: i64, origine: &str, utilisateur_id: &str, maintenant: &str,
) -> Result<(), String> {
    let dossier = tx.dossier().to_string();
    tx.executer(
        "INSERT INTO paiement
         (id, vente_id, montant, mode, date_paiement,
          auteur_id, cree_le, cree_par, origine, dossier_id)
         VALUES (?1,?2,?3,'retour',?4,?5,?4,?5,?7,?6)",
        &parametres![uuid::Uuid::new_v4().to_string(), vente_id, part, maintenant, utilisateur_id, dossier.clone(), origine],
    )
    .map_err(|e| e.0)?;
    let v = versements_sur(tx, vente_id)?;
    let actuel = statut_de_la_vente_sur(tx, vente_id)?.unwrap_or_default();
    let statut = crate::coeur::etats::statut_apres_retour(&actuel, v.total, v.paye);
    tx.executer(
        "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
        &parametres![statut, maintenant, vente_id, dossier],
    )
    .map_err(|e| e.0)?;
    if statut == "payee" {
        crate::creances::solder_piece_sur(tx, vente_id, maintenant)?;
    }
    Ok(())
}

/// Ce que l'article revenu a eteint sur une vente d'avant lui.
#[derive(Default)]
pub(crate) struct DetteDOrigine {
    pub eteint: i64,
    /// La vente qui devait, et si elle etait passee en perte.
    dette: Option<(String, bool)>,
}

/// D75 : l'article qui revient avait ete paye par un article rendu, dont la
/// vente doit de nouveau — son cheque a ete rejete, son reglement annule.
/// Cet argent n'est jamais entre : la valeur eteint cette dette-la avant
/// que quoi que ce soit ne sorte. D'echange en echange, on remonte jusqu'a
/// la premiere vente ; chaque report traverse perd ce qui en est repris.
pub(crate) fn eteindre_dette_d_origine_sur(
    tx: &mut impl Acces, vente_id: &str, valeur: i64, origine: &str, utilisateur_id: &str, maintenant: &str,
) -> Result<DetteDOrigine, String> {
    let dossier = tx.dossier().to_string();
    let mut fait = DetteDOrigine::default();
    let mut chemin: Vec<(String, Report)> = Vec::new();
    let (mut courante, mut porte) = (vente_id.to_string(), valeur);
    while porte > 0 && chemin.len() < ECHANGES_SUIVIS {
        let Some(report) = report_sur(tx, &courante)? else { break };
        porte = porte.min(report.argent + report.avoir);
        let (premiere, statut) = (report.premiere.clone(), report.statut.clone());
        chemin.push((courante, report));
        let part = if statut == "annulee" { 0 } else { porte.min(versements_sur(tx, &premiere)?.reste_du()) };
        if part > 0 {
            eteindre_dette_sur(tx, &premiere, part, origine, utilisateur_id, maintenant)?;
            for (payee, r) in &mut chemin {
                let en_argent = part.min(r.argent);
                r.argent -= en_argent;
                r.avoir -= part - en_argent;
                for (forme, montant) in [(REPRIS_ARGENT, en_argent), (REPRIS_AVOIR, part - en_argent)] {
                    if montant > 0 {
                        tx.executer(
                            "INSERT INTO avoir
                             (id, client_id, retour_id, vente_utilisation_id, montant, statut, cree_le, origine, dossier_id)
                             SELECT CAST(?1 AS TEXT), v.client_id, CAST(?2 AS TEXT), v.id, CAST(?4 AS BIGINT), 'consomme',
                                    CAST(?5 AS TEXT), CAST(?6 AS TEXT), v.dossier_id
                             FROM vente v WHERE v.id = ?3 AND v.dossier_id = ?7",
                            &parametres![
                                uuid::Uuid::new_v4().to_string(), r.retour_id.clone(), payee.clone(), montant,
                                maintenant, forme, dossier.clone()
                            ],
                        )
                        .map_err(|e| e.0)?;
                    }
                }
            }
            fait.eteint += part;
            fait.dette = Some((premiere.clone(), statut == "irrecouvrable"));
            porte -= part;
        }
        courante = premiere;
    }
    Ok(fait)
}

/// Une somme d'argent lue dans la transaction, 0 si rien.
fn montant(acces: &mut impl Acces, sql: &str, params: &[crate::base::Valeur]) -> Result<i64, String> {
    Ok(acces.lire_une(sql, params, |r| r.get::<i64>(0)).map_err(|e| e.0)?.unwrap_or(0))
}

/// Le client est-il le client de passage ? `client` est cloisonnee.
fn est_client_generique_sur(acces: &mut impl Acces, client_id: &str) -> bool {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT est_generique FROM client WHERE id = ?1 AND dossier_id = ?2",
            &parametres![client_id, dossier],
            |r| r.get::<i64>(0),
        )
        .ok()
        .flatten()
        .map(|v| v != 0)
        .unwrap_or(false)
}

/// Sortie de caisse d'un remboursement. Refus plutot qu'ecriture
/// manquante : rendre de l'argent sans mouvement cree un manque
/// inexplicable a la cloture.
pub fn enregistrer_sortie_caisse_sur(
    acces: &mut impl Acces,
    montant: i64,
    mode: &str,
    operation_id: &str,
    motif: &str,
    utilisateur_id: &str,
    maintenant: &str,
) -> Result<(), String> {
    let dossier = acces.dossier().to_string();
    crate::plafonds::exiger_remboursement_sur(acces, montant)?;
    let sid = crate::caisses::exiger_sur(acces, None)?;
    acces
        .executer(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif,
              operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1, ?2, 'sortie', ?3, ?4, ?5, ?6, ?7, ?7, ?8, 'app', ?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                sid,
                mode,
                montant,
                motif,
                operation_id,
                maintenant,
                utilisateur_id,
                dossier
            ],
        )
        .map_err(|e| e.0)
        .map(|_| ())
}

/// L'avoir d'un geste de retour : UNE piece AVC, qu'on rende un article
/// ou plusieurs. Le premier article la cree (numero reserve dans la
/// transaction), les suivants y ajoutent leur ligne ; chacun garde sa
/// ligne `avoir` (son `retour_id`), toutes sur la meme `piece_id` —
/// le credit ouvert et le remboursement d'un avoir se lisent par piece.
#[derive(Default)]
pub struct AvoirDuRetour {
    piece: Option<(String, String)>,
    total: i64,
}

impl AvoirDuRetour {
    /// Le numero de la piece AVC, si le geste en a cree une.
    pub fn numero(&self) -> Option<String> {
        self.piece.as_ref().map(|(_, n)| n.clone())
    }
}

/// Cree l'avoir ET sa piece commerciale AVC-AAAA-NNNNN.
///
/// Un avoir est un engagement financier envers le client : il doit
/// exister un document numerote et imprimable, sinon le client repart
/// avec une promesse non opposable.
///
/// La piece nait au premier article du geste.
#[allow(clippy::too_many_arguments)]
pub fn creer_avoir_client_sur(
    acces: &mut impl Acces,
    avoir: &mut AvoirDuRetour,
    client_id: &str,
    retour_id: &str,
    montant: i64,
    maintenant: &str,
    article_id: &str,
    unite_vente_id: &str,
    quantite: f64,
    auteur_id: &str,
) -> Result<String, String> {
    let dossier = acces.dossier().to_string();
    if avoir.piece.is_none() {
        let numero = reserver_numero_sur(acces, "avoir_client")?;
        let piece_id = uuid::Uuid::new_v4().to_string();
        acces
            .executer(
                "INSERT INTO piece_commerciale
                 (id, type_piece, numero, statut, tiers_type, tiers_id,
                  auteur_id, date_piece, remise_globale, note,
                  cree_le, modifie_le, origine, dossier_id)
                 VALUES (?1,'avoir_client',?2,'emis','client',?3,?4,?5,0.0,?6,?5,?5,'retour',?7)",
                &parametres![
                    piece_id.clone(),
                    numero.clone(),
                    client_id,
                    auteur_id,
                    maintenant,
                    format!("Avoir sur retour — {} F", montant),
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        avoir.piece = Some((piece_id, numero));
    }
    let (piece_id, numero) = avoir.piece.clone().unwrap_or_default();
    avoir.total += montant;

    acces
        .executer(
            "INSERT INTO avoir
             (id, client_id, retour_id, piece_id, montant, statut, cree_le, origine, dossier_id)
             VALUES (?1, ?2, ?3, ?4, ?5, 'ouvert', ?6, 'app', ?7)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                client_id,
                retour_id,
                piece_id.clone(),
                montant,
                maintenant,
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
    // La note dit le total du geste, pas celui du premier article.
    acces
        .executer(
            "UPDATE piece_commerciale SET note = ?1 WHERE id = ?2 AND dossier_id = ?3",
            &parametres![format!("Avoir sur retour — {} F", avoir.total), piece_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;

    let prix_u = if quantite > 0.0 { (montant as f64 / quantite).round() as i64 } else { montant };
    acces
        .executer(
            "INSERT INTO ligne_piece
             (id, piece_id, article_id, unite_vente_id, quantite,
              prix_unitaire, remise_pct, remise_montant,
              taux_tva, montant_tva, montant_ht, cree_le, dossier_id)
             VALUES (?1,?2,?3,?4,?5,?6,0.0,0,0.0,0,?7,?8,?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                piece_id,
                article_id,
                unite_vente_id,
                quantite,
                prix_u,
                montant,
                maintenant,
                dossier
            ],
        )
        .map_err(|e| e.0)?;

    Ok(numero)
}

/// Un article coche dans la fenetre de retour : la ligne de la vente,
/// et combien en revient.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ArticleRendu {
    #[serde(alias = "ligneVenteId")]
    pub ligne_vente_id: String,
    pub quantite: f64,
}

/// Un article que le client prend en echange.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ArticlePris {
    #[serde(alias = "articleId")]
    pub article_id: String,
    #[serde(alias = "uniteVenteId")]
    pub unite_vente_id: String,
    pub quantite: f64,
}

/// Ce qu'un article rendu a fait, pour le bilan du geste.
struct LigneRendue {
    retour_id: String,
    montant_credit: i64,
    part_creance: i64,
    part_client: i64,
    part_especes: i64,
    part_avoir: i64,
    article_id: String,
    unite_vente_id: String,
    quantite: f64,
    depot_source_id: String,
    client_id: String,
    client_generique: bool,
    /// La vente dont ce retour a eteint la dette, et si elle etait perdue.
    dette: Option<(String, bool)>,
}

/// Un article qui revient, DANS la transaction de l'appelant : le stock
/// remonte, le retour s'ecrit, la dette s'eteint d'abord (D33), puis le
/// client recoit sa part — en argent ou en avoir selon ce qu'il a verse
/// (D15). En echange, sa part paie l'article pris : c'est
/// `vendre_les_articles_pris`, une fois pour tout le geste.
///
/// Chaque lecture voit les ecritures des articles precedents du meme
/// geste : les gardes (« pas plus que vendu », « jamais plus que
/// verse ») s'additionnent d'un article a l'autre.
#[allow(clippy::too_many_arguments)]
fn retourner_une_ligne(
    tx: &mut impl Acces,
    avoir: &mut AvoirDuRetour,
    retour_id: String,
    vente_id: &str,
    ligne_vente_id: &str,
    quantite: f64,
    mode_resolution: &str,
    mode_encaissement: Option<&str>,
    utilisateur_id: &str,
    maintenant: &str,
) -> Result<LigneRendue, String> {
    let dossier = tx.dossier().to_string();

    // La ligne doit etre DE cette vente : un retour groupe ne melange
    // pas deux factures.
    let (article_id, unite_vente_id, depot_source_id, facteur, prix_pratique, client_id, qte_vendue):
        (String, String, String, f64, i64, String, f64) = tx
        .lire_une(
            "SELECT lv.article_id, lv.unite_vente_id, lv.depot_source_id,
                    u.facteur, lv.prix_pratique, v.client_id, lv.quantite
             FROM ligne_vente lv
             JOIN unite_vente u ON u.id = lv.unite_vente_id
             JOIN vente v ON v.id = lv.vente_id
             WHERE lv.id = ?1 AND lv.vente_id = ?3 AND lv.dossier_id = ?2",
            &parametres![ligne_vente_id, dossier.clone(), vente_id],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<f64>(3)?,
                    r.get::<i64>(4)?,
                    r.get::<String>(5)?,
                    r.get::<f64>(6)?,
                ))
            },
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Ligne de vente introuvable".to_string())?;

    // ---- GARDE 1 : pas plus que vendu, par LIGNE.
    let deja_retourne: f64 = tx
        .lire_une(
            "SELECT CAST(COALESCE(SUM(quantite), 0) AS DOUBLE PRECISION) FROM retour
             WHERE vente_id = ?1 AND dossier_id = ?4
               AND (ligne_vente_id = ?2
                    OR (ligne_vente_id IS NULL AND article_id = ?3))",
            &parametres![vente_id, ligne_vente_id, article_id.clone(), dossier.clone()],
            |r| r.get::<f64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0.0);

    let retournable = qte_vendue - deja_retourne;
    if quantite <= 0.0 {
        return Err("La quantité retournée doit être positive".to_string());
    }
    if quantite > retournable + 1e-9 {
        return Err(format!(
            "Quantité trop élevée : {} vendue(s), {} déjà retournée(s), \
             il reste {} retournable(s).",
            qte_vendue,
            deja_retourne,
            retournable.max(0.0)
        ));
    }

    let montant_credit: i64 = (prix_pratique as f64 * quantite).round() as i64;
    let quantite_base = quantite * facteur;

    // ---- GARDE 2 : le retour eteint d'abord la dette (D33).
    let part_ici = montant_credit.min(versements_sur(tx, vente_id)?.reste_du());
    let d_origine =
        eteindre_dette_d_origine_sur(tx, vente_id, montant_credit - part_ici, "retour", utilisateur_id, maintenant)?;
    let part_creance = part_ici + d_origine.eteint;
    let dette = if part_ici > 0 {
        let perdue = statut_de_la_vente_sur(tx, vente_id)?.as_deref() == Some("irrecouvrable");
        Some((vente_id.to_string(), perdue))
    } else {
        d_origine.dette
    };
    // Relu : la valeur reportee a pu baisser.
    let argent = versements_sur(tx, vente_id)?;
    let echange = mode_resolution == "echange";

    // Seconde borne : jamais plus que ce que le client a verse.
    let crate::coeur::annulations::Versements {
        verse: verse_reel, verse_avoir, rembourse: rembourse_deja, avoirs_rendus: avoirs_deja_rendus, ..
    } = argent;
    let (plafond_especes, plafond_total) = (argent.plafond_especes(), argent.plafond_total());
    let part_client_brute = montant_credit - part_creance;
    let (part_especes, part_avoir, non_attribue) = if echange {
        (0, 0, 0)
    } else {
        crate::coeur::calcul::repartir_retour(part_client_brute, plafond_especes, plafond_total)
    };
    let part_client = part_especes + part_avoir;
    if non_attribue > 0 {
        crate::journal::anomalie_sur(tx, "retour", &retour_id, Some(utilisateur_id), serde_json::json!({
            "message": format!("Retour : {non_attribue} F ni imputables ni remboursables (versé {verse_reel}, par avoir {verse_avoir}, déjà remboursé {rembourse_deja}, avoirs rendus {avoirs_deja_rendus})"),
            "non_attribue": non_attribue, "verse": verse_reel, "verse_avoir": verse_avoir,
            "rembourse_deja": rembourse_deja, "avoirs_rendus": avoirs_deja_rendus, "vente_id": vente_id,
        }));
    }

    // ---- 1. Le stock remonte — TOUJOURS.
    tx.executer(
        "INSERT INTO mouvement_stock
         (id, article_id, depot_id, type_mouvement, quantite_delta,
          operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
         VALUES (?1, ?2, ?3, 'retour', ?4, ?5, ?6, ?7, ?7, ?6, 'app', ?8)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            article_id.clone(),
            depot_source_id.clone(),
            quantite_base,
            retour_id.clone(),
            utilisateur_id,
            maintenant,
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    // ---- 2. Le retour.
    tx.executer(
        "INSERT INTO retour
         (id, vente_id, ligne_vente_id, article_id, unite_vente_id, quantite,
          depot_reintegration_id, mode_resolution, montant_credit,
          reliquat, reliquat_resolution, auteur_id, date_retour,
          cree_le, cree_par, origine, dossier_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,0,?10,?11,?12,?12,?11,'app',?13)",
        &parametres![
            retour_id.clone(),
            vente_id,
            ligne_vente_id,
            article_id.clone(),
            unite_vente_id.clone(),
            quantite,
            depot_source_id.clone(),
            mode_ecrit(mode_resolution),
            montant_credit,
            mode_encaissement.unwrap_or("aucun"),
            utilisateur_id,
            maintenant,
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    // ---- 2 bis. La part qui eteint la dette : un paiement 'retour'.
    if part_ici > 0 {
        eteindre_dette_sur(tx, vente_id, part_ici, "retour", utilisateur_id, maintenant)?;
    }

    // D40 — pas d'avoir au client de passage.
    let client_generique = est_client_generique_sur(tx, &client_id);
    if client_generique && mode_resolution == "avoir_conserve" {
        return Err("Pas d'avoir pour un client comptant. \
                    Choisir remboursement ou échange."
            .to_string());
    }

    // ---- 3. Le solde eventuel — uniquement ce que le client a verse.
    match mode_resolution {
        "remboursement" => {
            if part_especes > 0 {
                enregistrer_sortie_caisse_sur(
                    tx, part_especes, mode_encaissement.unwrap_or("especes"), &retour_id,
                    "remboursement", utilisateur_id, maintenant,
                )?;
            }
            // La part payee avec un avoir revient en avoir, meme quand
            // le client demande un remboursement (D15). Un client de
            // passage n'a pas d'avoir a consommer (D40) : part nulle.
            if part_avoir > 0 {
                if client_generique {
                    return Err("Cette vente a été payée avec un avoir : \
                                il ne peut pas être remboursé en espèces."
                        .to_string());
                }
                creer_avoir_client_sur(
                    tx, avoir, &client_id, &retour_id, part_avoir, maintenant,
                    &article_id, &unite_vente_id, quantite, utilisateur_id,
                )?;
            }
        }
        "avoir_conserve" if part_client > 0 => {
            creer_avoir_client_sur(
                tx, avoir, &client_id, &retour_id, part_client, maintenant,
                &article_id, &unite_vente_id, quantite, utilisateur_id,
            )?;
        }
        _ => {}
    }

    // ---- 4. Journal.
    tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1, 'retour_enregistre', 'retour', ?2, ?3, ?4, 'app', ?5, ?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            retour_id.clone(),
            utilisateur_id,
            serde_json::json!({ "mode": mode_resolution, "credit": montant_credit }).to_string(),
            maintenant,
            dossier
        ],
    )
    .map_err(|e| e.0)?;

    Ok(LigneRendue {
        retour_id,
        montant_credit,
        part_creance,
        part_client,
        part_especes,
        part_avoir,
        article_id,
        unite_vente_id,
        quantite,
        depot_source_id,
        client_id,
        client_generique,
        dette,
    })
}

/// Le mode que porte la ligne `retour` : un echange s'y ecrit autrement
/// depuis que l'article pris se vend (D75).
fn mode_ecrit(mode_resolution: &str) -> &str {
    if mode_resolution == "echange" { ECHANGE_VENDU } else { mode_resolution }
}

/// L'identifiant de la vente nee d'un echange : juste avant celui du premier
/// article rendu. Le geste entier se retrouve depuis sa cle, sans colonne.
fn vente_de_l_echange(premier_retour: &str) -> Result<String, String> {
    let u = uuid::Uuid::parse_str(premier_retour).map_err(|_| "Clé de retour illisible.".to_string())?;
    Ok(uuid::Uuid::from_u128(u.as_u128().wrapping_sub(1)).to_string())
}

/// Ce qu'un echange a fait, pour la reponse.
#[derive(Default)]
struct BilanEchange {
    /// Ce que le client doit sur la nouvelle vente.
    du: i64,
    /// Positif : rendu au client. Negatif : paye par lui.
    reliquat: i64,
    numero_facture: Option<String>,
}

/// L'echange, une fois pour tout le geste (D75) : les articles pris se
/// vendent, au prix de reference, avec leur facture. La valeur rendue —
/// dette deja eteinte (D33) — paie cette vente ; le client ajoute ce qui
/// manque, ou recoit ce qui reste (argent dans la limite de ce qu'il a
/// verse, sinon avoir). La marchandise sort du magasin de la vente (D43),
/// sinon du magasin par defaut.
///
/// La valeur reportee s'ecrit deux fois, comme un avoir consomme en
/// naissant : une ligne `avoir` (le retour qui la donne, la vente qu'elle
/// paie) et un paiement `avoir`, que tout compte deja a part de l'argent.
///
/// Le plafond de credit ne se juge pas : la dette existait, elle change de
/// vente. Elle garde aussi son echeance et sa nature : si la premiere vente
/// etait irrecouvrable, ce qui reste du l'est encore.
#[allow(clippy::too_many_arguments)]
fn vendre_les_articles_pris(
    tx: &mut impl Acces,
    avoir: &mut AvoirDuRetour,
    vente_id: &str,
    rendues: &[LigneRendue],
    pris: &[ArticlePris],
    mode_encaissement: Option<&str>,
    mode_reliquat_positif: Option<&str>,
    mode_encaissement_reliquat: Option<&str>,
    utilisateur_id: &str,
    maintenant: &str,
) -> Result<BilanEchange, String> {
    let dossier = tx.dossier().to_string();
    let premier = rendues.first().ok_or_else(|| "Aucun article rendu.".to_string())?;
    let credit: i64 = rendues.iter().map(|l| l.montant_credit).sum();
    let valeur = credit - rendues.iter().map(|l| l.part_creance).sum::<i64>();

    let depot_remplacement: String = match tx
        .lire_une(
            "SELECT id FROM depot WHERE id = ?1 AND actif = 1 AND dossier_id = ?2",
            &parametres![premier.depot_source_id.clone(), dossier.clone()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
    {
        Some(id) => id,
        None => tx
            .lire_une(
                "SELECT id FROM depot WHERE est_defaut = 1 AND actif = 1
                 AND dossier_id = ?1 LIMIT 1",
                &parametres![dossier.clone()],
                |r| r.get::<String>(0),
            )
            .map_err(|e| e.0)?
            .ok_or_else(|| {
                "Aucun magasin actif pour sortir le remplacement. \
                 Vérifier Paramètres → Magasins."
                    .to_string()
            })?,
    };

    // ---- 1. La vente des articles pris.
    let mut lignes = Vec::with_capacity(pris.len());
    for p in pris {
        let u = crate::unites::lire_sur(tx, &p.article_id, &p.unite_vente_id)?;
        crate::coeur::saisie::verifier_ligne(p.quantite, u.facteur, u.reference_ttc)?;
        lignes.push(crate::argent::ParamsLigneInput {
            article_id: p.article_id.clone(),
            unite_vente_id: p.unite_vente_id.clone(),
            depot_source_id: depot_remplacement.clone(),
            source_approvisionnement: "stock".to_string(),
            quantite: p.quantite,
            facteur: u.facteur,
            prix_reference: u.reference_ttc,
            prix_pratique: u.reference_ttc,
            taux_tva: Some(u.taux),
            a_decouvert: None,
        });
    }
    let nouvelle = vente_de_l_echange(&premier.retour_id)?;
    tx.executer(
        "INSERT INTO vente
         (id, client_id, depot_id, mode_reglement, auteur_id, statut,
          date_vente, cree_le, modifie_le, cree_par, modifie_par, origine, dossier_id)
         VALUES (?1,?2,?3,'comptant',?4,'creance_ouverte',?5,?5,?5,?4,?4,'echange',?6)",
        &parametres![
            nouvelle.clone(), premier.client_id.clone(), depot_remplacement, utilisateur_id, maintenant, dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    let mut total = 0;
    for l in &lignes {
        total += crate::argent::ecrire_ligne_de_vente_sur(tx, &nouvelle, l, utilisateur_id, maintenant)?;
    }

    // ---- 2. La valeur rendue la paie.
    let argent = versements_sur(tx, vente_id)?;
    let (en_argent, en_avoir, non_attribue) =
        crate::coeur::calcul::repartir_retour(valeur, argent.plafond_especes(), argent.plafond_total());
    if non_attribue > 0 {
        crate::journal::anomalie_sur(tx, "retour", &premier.retour_id, Some(utilisateur_id), serde_json::json!({
            "message": format!("Échange : {non_attribue} F de marchandise rendue que le client n'avait pas payés"),
            "non_attribue": non_attribue, "vente_id": vente_id,
        }));
    }
    let partage = crate::coeur::calcul::partager_echange(credit, total, en_argent, en_avoir);
    for (origine, montant) in [(REPORT_ARGENT, partage.reporte_argent), (REPORT_AVOIR, partage.reporte_avoir)] {
        if montant > 0 {
            tx.executer(
                "INSERT INTO avoir
                 (id, client_id, retour_id, vente_utilisation_id, montant, statut, cree_le, origine, dossier_id)
                 VALUES (?1,?2,?3,?4,?5,'consomme',?6,?7,?8)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(), premier.client_id.clone(), premier.retour_id.clone(),
                    nouvelle.clone(), montant, maintenant, origine, dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }
    }
    let moyen = mode_encaissement.unwrap_or("especes");
    for (mode, origine, montant) in [
        ("avoir", REPORT_ARGENT, partage.reporte_argent + partage.reporte_avoir),
        (moyen, "app", partage.complement),
    ] {
        if montant > 0 {
            tx.executer(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement, auteur_id, cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?5,?6,?7,?8)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(), nouvelle.clone(), montant, mode, maintenant,
                    utilisateur_id, origine, dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }
    }
    if partage.complement > 0 {
        // Le client paie la difference : entree reelle, sur sa vente.
        let sid = crate::caisses::exiger_sur(tx, None)?;
        tx.executer(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif,
              operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1, ?2, 'entree', ?3, ?4, 'complement_echange',
                     ?5, ?6, ?6, ?7, 'app', ?8)",
            &parametres![
                uuid::Uuid::new_v4().to_string(), sid, moyen, partage.complement, nouvelle.clone(),
                maintenant, utilisateur_id, dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
    }
    let statut = crate::coeur::calcul::libelle_statut_vente(&crate::coeur::calcul::statut_vente(total, total - partage.du));
    tx.executer(
        "UPDATE vente SET statut = ?1, mode_reglement = ?2 WHERE id = ?3 AND dossier_id = ?4",
        &parametres![statut, if partage.du > 0 { "credit" } else { "comptant" }, nouvelle.clone(), dossier.clone()],
    )
    .map_err(|e| e.0)?;
    crate::creances::solder_residu_sur(tx, &nouvelle, utilisateur_id, maintenant)?;
    tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'vente_creee','vente',?2,?3,?4,'echange',?5,?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), nouvelle.clone(), utilisateur_id,
            serde_json::json!({ "total": total, "regle": total - partage.du, "echange_de": vente_id }).to_string(),
            maintenant, dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    // D50 : un client « parti » qui repart avec un article est revenu.
    crate::argent::prospect_devient_client_sur(tx, &premier.client_id, &dossier, maintenant)?;
    let facture = crate::argent::facturer_la_vente_sur(tx, nouvelle.clone(), premier.client_id.clone(), None, "Pris en échange")?;
    // La dette garde l'echeance, et la perte, de la vente d'ou elle vient.
    let (endettee, perdue) = rendues
        .iter()
        .filter_map(|l| l.dette.clone())
        .max_by_key(|d| d.1)
        .unwrap_or_else(|| (vente_id.to_string(), false));
    if partage.du > 0 {
        tx.executer(
            "UPDATE piece_commerciale SET date_echeance =
                (SELECT p.date_echeance FROM vente v JOIN piece_commerciale p ON p.id = v.piece_id
                 WHERE v.id = ?2 AND v.dossier_id = ?3)
             WHERE id = ?1 AND dossier_id = ?3",
            &parametres![facture["piece_id"].as_str().unwrap_or_default(), endettee.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
    }
    if perdue && partage.du > 0 {
        let (motif, date_marque) = tx
            .lire_une(
                "SELECT motif, date_marque FROM creance_irrecouvrable
                 WHERE vente_id = ?1 AND dossier_id = ?2 ORDER BY date_marque DESC LIMIT 1",
                &parametres![endettee, dossier.clone()],
                |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
            )
            .map_err(|e| e.0)?
            .unwrap_or_else(|| ("Créance perdue avant l'échange".to_string(), maintenant.to_string()));
        tx.executer(
            "UPDATE vente SET statut = 'irrecouvrable' WHERE id = ?1 AND dossier_id = ?2",
            &parametres![nouvelle.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
        tx.executer(
            "INSERT INTO creance_irrecouvrable
             (id, vente_id, motif, auteur_id, date_marque, cree_le, origine, dossier_id)
             VALUES (?1,?2,?3,?4,?5,?6,'echange',?7)",
            &parametres![uuid::Uuid::new_v4().to_string(), nouvelle, motif, utilisateur_id, date_marque, maintenant, dossier],
        )
        .map_err(|e| e.0)?;
    }

    // ---- 3. Ce qui reste au client.
    let reste = partage.rendu_argent + partage.rendu_avoir;
    if reste > 0 {
        let rembourser = matches!(mode_reliquat_positif, Some("remboursement"))
            || (premier.client_generique && mode_reliquat_positif.is_none());
        let (especes, garde) = if rembourser { (partage.rendu_argent, partage.rendu_avoir) } else { (0, reste) };
        // D40 : un client de passage ne garde pas d'avoir.
        if garde > 0 && premier.client_generique {
            return Err("Pas d'avoir pour un client comptant. \
                        Le reliquat doit être remboursé."
                .to_string());
        }
        if especes > 0 {
            enregistrer_sortie_caisse_sur(
                tx, especes, mode_encaissement_reliquat.unwrap_or("especes"),
                &premier.retour_id, "remboursement_reliquat", utilisateur_id, maintenant,
            )?;
        }
        if garde > 0 {
            // L'avoir se porte sur la piece AVC article par article, au
            // prorata de ce que chacun a rendu.
            let poids: Vec<i64> = rendues.iter().map(|l| l.montant_credit).collect();
            for (l, part) in rendues.iter().zip(crate::coeur::calcul::repartir_au_prorata(garde, &poids)) {
                if part > 0 {
                    creer_avoir_client_sur(
                        tx, avoir, &l.client_id, &l.retour_id, part, maintenant,
                        &l.article_id, &l.unite_vente_id, l.quantite, utilisateur_id,
                    )?;
                }
            }
        }
    }
    Ok(BilanEchange {
        du: partage.du,
        reliquat: reste - partage.complement,
        numero_facture: facture["numero"].as_str().map(str::to_string),
    })
}

#[allow(clippy::too_many_arguments)]
pub fn enregistrer_retour_sur_base(
    base: &mut Base,
    vente_id: String,
    ligne_vente_id: String,
    quantite: f64,
    mode_resolution: String,
    mode_encaissement: Option<String>,
    article_remplacement_id: Option<String>,
    unite_remplacement_id: Option<String>,
    quantite_remplacement: Option<f64>,
    mode_reliquat_positif: Option<String>,
    mode_encaissement_reliquat: Option<String>,
) -> Result<serde_json::Value, String> {
    // TOUT le retour dans UNE transaction : un remboursement refuse
    // faute de caisse ne doit laisser ni stock remonte ni ligne posee.
    crate::coeur::saisie::verifier_retour(&mode_resolution, &[mode_encaissement.as_deref(), mode_encaissement_reliquat.as_deref()])?;
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let utilisateur_id = id_utilisateur_courant_sur(&mut tx);
    let maintenant = maintenant_iso();
    let mut avoir = AvoirDuRetour::default();
    exiger_retournable_sur(&mut tx, &vente_id)?;

    let l = retourner_une_ligne(
        &mut tx, &mut avoir, uuid::Uuid::new_v4().to_string(), &vente_id, &ligne_vente_id, quantite, &mode_resolution,
        mode_encaissement.as_deref(), &utilisateur_id, &maintenant,
    )?;
    let mut bilan = BilanEchange::default();
    if mode_resolution == "echange" {
        let (Some(article_id), Some(unite_vente_id), Some(quantite)) =
            (article_remplacement_id, unite_remplacement_id, quantite_remplacement)
        else {
            return Err("Échange : ajouter au moins un article que le client prend.".to_string());
        };
        bilan = vendre_les_articles_pris(
            &mut tx, &mut avoir, &vente_id, std::slice::from_ref(&l),
            &[ArticlePris { article_id, unite_vente_id, quantite }],
            mode_encaissement.as_deref(), mode_reliquat_positif.as_deref(),
            mode_encaissement_reliquat.as_deref(), &utilisateur_id, &maintenant,
        )?;
    }
    // D41 : le retour qui eteint la dette a 5 F pres la solde ici.
    if l.part_creance > 0 {
        crate::creances::solder_residu_sur(&mut tx, &vente_id, &utilisateur_id, &maintenant)?;
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "retour_id":      l.retour_id,
        "montant_credit": l.montant_credit,
        "part_creance":   l.part_creance - bilan.du,
        "part_client":    l.part_client,
        "part_especes":   l.part_especes,
        "part_avoir":     l.part_avoir,
        "reliquat":       bilan.reliquat,
        "numero_avoir":   avoir.numero(),
        "numero_facture": bilan.numero_facture,
    }))
}

/// Le retour de PLUSIEURS articles d'une vente, en un geste : la fenetre
/// de retour coche les articles (et, en echange, ce que le client prend).
/// Tout ou rien — un article refuse (trop rendu, caisse fermee, plafond)
/// n'en laisse aucun derriere lui. Une seule piece AVC pour le geste ;
/// les articles pris en echange font UNE vente. Nee sur `Base` (D22) :
/// la fenetre ne parle plus qu'au serveur.
#[allow(clippy::too_many_arguments)]
pub fn enregistrer_retour_groupe_sur_base(
    base: &mut Base,
    vente_id: String,
    articles: Vec<ArticleRendu>,
    mode_resolution: String,
    mode_encaissement: Option<String>,
    pris: Vec<ArticlePris>,
    mode_reliquat_positif: Option<String>,
    mode_encaissement_reliquat: Option<String>,
) -> Result<serde_json::Value, String> {
    enregistrer_retour_groupe_avec_cle_sur_base(
        base, None, vente_id, articles, mode_resolution, mode_encaissement, pris,
        mode_reliquat_positif, mode_encaissement_reliquat,
    )
}

/// Le retour, avec la cle tiree par l'ecran (D71, comme la vente : D67).
///
/// Le reseau tombe apres l'ecriture : l'ecran disait « Retour refuse », le
/// vendeur recommencait, et un retour partiel rendait l'argent et le stock
/// deux fois. La cle — un uuid par ouverture de la fenetre — devient
/// l'identifiant du premier article rendu, et les suivants s'en deduisent
/// (`id_du_geste`) : un second envoi retrouve le geste et rend la meme
/// reponse, sans rien ecrire. Cherchee AVANT tous les refus : la caisse
/// fermee entre-temps ne fait pas d'un retour ecrit une erreur.
#[allow(clippy::too_many_arguments)]
pub fn enregistrer_retour_groupe_avec_cle_sur_base(
    base: &mut Base,
    cle: Option<String>,
    vente_id: String,
    articles: Vec<ArticleRendu>,
    mode_resolution: String,
    mode_encaissement: Option<String>,
    pris: Vec<ArticlePris>,
    mode_reliquat_positif: Option<String>,
    mode_encaissement_reliquat: Option<String>,
) -> Result<serde_json::Value, String> {
    let Some(cle) = crate::utils::cle_de_geste(cle, "de retour")? else {
        return ecrire_retour_groupe_sur_base(
            base, &uuid::Uuid::new_v4().to_string(), vente_id, articles, mode_resolution, mode_encaissement,
            pris, mode_reliquat_positif, mode_encaissement_reliquat,
        );
    };
    let deja = |base: &mut Base| retour_deja_enregistre_sur(base, &cle, &vente_id, &articles, &mode_resolution, &pris);
    if let Some(r) = deja(base)? {
        return Ok(r);
    }
    let refus = match ecrire_retour_groupe_sur_base(
        base, &cle, vente_id.clone(), articles.clone(), mode_resolution.clone(), mode_encaissement, pris.clone(),
        mode_reliquat_positif, mode_encaissement_reliquat,
    ) {
        Ok(r) => return Ok(r),
        Err(e) => e,
    };
    // Deux envois en meme temps : l'autre a ecrit le premier, et c'est son
    // identifiant qui a fait refuser celui-ci.
    match deja(base)? {
        Some(r) => Ok(r),
        None => Err(refus),
    }
}

/// L'identifiant du `rang`-ieme article d'un geste : la cle, puis la cle
/// plus un, plus deux… Le geste entier se retrouve ainsi depuis sa cle,
/// sans colonne de plus.
fn id_du_geste(cle: &str, rang: usize) -> Result<String, String> {
    let u = uuid::Uuid::parse_str(cle).map_err(|_| "Clé de retour illisible.".to_string())?;
    Ok(uuid::Uuid::from_u128(u.as_u128().wrapping_add(rang as u128)).to_string())
}

/// Le geste deja ecrit sous cette cle : la reponse du premier envoi,
/// relue des ecritures, avec `deja_enregistree`. En mode avoir et echange,
/// `part_especes` et `part_avoir` disent ce qui s'est ecrit ; le premier
/// envoi y dit comment la vente avait ete payee (la fenetre ne les lit
/// qu'en remboursement). Le meme geste seulement :
/// d'autres articles, quantites ou mode sous la meme cle sont refuses — la
/// premiere reponse ferait croire que la seconde saisie est passee.
fn retour_deja_enregistre_sur(
    base: &mut Base,
    cle: &str,
    vente_id: &str,
    articles: &[ArticleRendu],
    mode_resolution: &str,
    pris: &[ArticlePris],
) -> Result<Option<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    type Rendu = (String, f64, String, i64, String);
    let mut ids: Vec<String> = Vec::new();
    let mut rendus: Vec<Rendu> = Vec::new();
    loop {
        let id = id_du_geste(cle, ids.len())?;
        let lu: Option<Rendu> = base
            .lire_une(
                "SELECT COALESCE(ligne_vente_id, ''), quantite, mode_resolution, montant_credit, date_retour
                 FROM retour WHERE id = ?1 AND vente_id = ?2 AND dossier_id = ?3",
                &parametres![id.clone(), vente_id, dossier.clone()],
                |r| {
                    Ok((r.get::<String>(0)?, r.get::<f64>(1)?, r.get::<String>(2)?, r.get::<i64>(3)?, r.get::<String>(4)?))
                },
            )
            .map_err(|e| e.0)?;
        let Some(l) = lu else { break };
        ids.push(id);
        rendus.push(l);
    }
    let Some((_, _, mode, _, date)) = rendus.first().cloned() else { return Ok(None) };

    let pareil = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let echange = mode == ECHANGE_VENDU;
    // Ecrit par une version d'avant D75, renvoye depuis : l'article pris n'a
    // pas de vente, les articles rendus suffisent a le reconnaitre.
    let ancien = mode == crate::coeur::calcul::RETOUR_HORS_CA && mode_resolution == mode;
    let nouvelle = vente_de_l_echange(cle)?;
    let mut meme_geste = (ancien || mode == mode_ecrit(mode_resolution))
        && rendus.len() == articles.len()
        && rendus.iter().zip(articles).all(|(l, a)| l.0 == a.ligne_vente_id && pareil(l.1, a.quantite));
    let (mut du, mut numero_facture) = (0, None);
    if meme_geste && echange {
        let lues: Vec<(String, String, f64, i64)> = base
            .lire_plusieurs(
                "SELECT article_id, unite_vente_id, quantite, prix_pratique
                 FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
                &parametres![nouvelle.clone(), dossier.clone()],
                |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<f64>(2)?, r.get::<i64>(3)?)),
            )
            .map_err(|e| e.0)?;
        let total: i64 = lues.iter().map(|l| (l.3 as f64 * l.2).round() as i64).sum();
        let mut vendues: Vec<(String, String, f64)> = lues.into_iter().map(|l| (l.0, l.1, l.2)).collect();
        let mut demandes: Vec<(String, String, f64)> =
            pris.iter().map(|p| (p.article_id.clone(), p.unite_vente_id.clone(), p.quantite)).collect();
        let ordre = |v: &mut Vec<(String, String, f64)>| {
            v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)))
        };
        ordre(&mut demandes);
        ordre(&mut vendues);
        meme_geste = demandes.len() == vendues.len()
            && demandes.iter().zip(&vendues).all(|(a, b)| a.0 == b.0 && a.1 == b.1 && pareil(a.2, b.2));
        // Ce que la vente devait en naissant : un reglement venu depuis ne
        // change pas la reponse du premier envoi.
        du = total - montant(
            base,
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS BIGINT) FROM paiement p JOIN vente v ON v.id = p.vente_id
             WHERE v.id = ?1 AND p.cree_le = v.cree_le AND v.dossier_id = ?2",
            &parametres![nouvelle.clone(), dossier.clone()],
        )?;
        numero_facture = base
            .lire_une(
                "SELECT pc.numero FROM vente v JOIN piece_commerciale pc ON pc.id = v.piece_id
                 WHERE v.id = ?1 AND v.dossier_id = ?2",
                &parametres![nouvelle.clone(), dossier.clone()],
                |r| r.get::<String>(0),
            )
            .map_err(|e| e.0)?;
    }
    if !meme_geste {
        return Err("Un premier envoi de ce retour est déjà enregistré, différent de celui-ci. \
                    Fermer la fenêtre et rouvrir la vente pour voir ce qui est revenu."
            .to_string());
    }

    // L'argent du geste : chaque ecriture porte l'identifiant d'un de ses
    // articles, ou l'instant du geste pour la dette eteinte.
    let (mut rembourse, mut reliquat_rendu, mut complement) = (0, 0, 0);
    let mut piece: Option<String> = None;
    // Le complement d'un echange porte la nouvelle vente.
    for id in ids.iter().chain(echange.then_some(&nouvelle)) {
        for (motif, somme) in [
            ("remboursement", &mut rembourse),
            ("remboursement_reliquat", &mut reliquat_rendu),
            ("complement_echange", &mut complement),
        ] {
            *somme += montant(
                base,
                "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM mouvement_caisse
                 WHERE operation_id = ?1 AND motif = ?2 AND dossier_id = ?3",
                &parametres![id.clone(), motif, dossier.clone()],
            )?;
        }
        if piece.is_none() {
            piece = base
                .lire_une(
                    "SELECT piece_id FROM avoir WHERE retour_id = ?1 AND piece_id IS NOT NULL AND dossier_id = ?2",
                    &parametres![id.clone(), dossier.clone()],
                    |r| r.get::<Option<String>>(0),
                )
                .map_err(|e| e.0)?
                .flatten();
        }
    }
    let part_creance = montant(
        base,
        "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM paiement
         WHERE mode = 'retour' AND date_paiement = ?2 AND dossier_id = ?3
           AND vente_id IN (SELECT v.id FROM vente v WHERE v.dossier_id = ?3
                              AND v.client_id = (SELECT x.client_id FROM vente x WHERE x.id = ?1 AND x.dossier_id = ?3))",
        &parametres![vente_id, date, dossier.clone()],
    )?;
    // Par les lignes de la piece : le montant d'EMISSION. La table `avoir`
    // bouge quand le client s'en sert (la ligne entamee garde sa valeur et
    // un solde s'y ajoute), la piece non.
    let (en_avoir, numero) = match piece {
        None => (0, None),
        Some(p) => (
            montant(
                base,
                "SELECT CAST(COALESCE(SUM(montant_ht), 0) AS BIGINT) FROM ligne_piece WHERE piece_id = ?1 AND dossier_id = ?2",
                &parametres![p.clone(), dossier.clone()],
            )?,
            base.lire_une(
                "SELECT numero FROM piece_commerciale WHERE id = ?1 AND dossier_id = ?2",
                &parametres![p, dossier],
                |r| r.get::<String>(0),
            )
            .map_err(|e| e.0)?,
        ),
    };
    let echange = echange || ancien;
    Ok(Some(serde_json::json!({
        "retours":          ids,
        "montant_credit":   rendus.iter().map(|l| l.3).sum::<i64>(),
        "part_creance":     part_creance - du,
        "part_client":      rembourse + if echange { 0 } else { en_avoir },
        "part_especes":     rembourse,
        "part_avoir":       if echange { 0 } else { en_avoir },
        "reliquat":         if echange { reliquat_rendu + en_avoir - complement } else { 0 },
        "numero_avoir":     numero,
        "numero_facture":   numero_facture,
        "deja_enregistree": true,
    })))
}

/// L'ecriture du geste, sous sa cle.
#[allow(clippy::too_many_arguments)]
fn ecrire_retour_groupe_sur_base(
    base: &mut Base,
    cle: &str,
    vente_id: String,
    articles: Vec<ArticleRendu>,
    mode_resolution: String,
    mode_encaissement: Option<String>,
    pris: Vec<ArticlePris>,
    mode_reliquat_positif: Option<String>,
    mode_encaissement_reliquat: Option<String>,
) -> Result<serde_json::Value, String> {
    let lignes: Vec<&str> = articles.iter().map(|a| a.ligne_vente_id.as_str()).collect();
    crate::coeur::pieces::verifier_retour_groupe(&lignes, &mode_resolution, pris.len())?;
    crate::coeur::saisie::verifier_retour(&mode_resolution, &[mode_encaissement.as_deref(), mode_encaissement_reliquat.as_deref()])?;

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let utilisateur_id = id_utilisateur_courant_sur(&mut tx);
    let maintenant = maintenant_iso();
    let mut avoir = AvoirDuRetour::default();
    exiger_retournable_sur(&mut tx, &vente_id)?;

    let mut rendues = Vec::with_capacity(articles.len());
    for (rang, a) in articles.iter().enumerate() {
        rendues.push(retourner_une_ligne(
            &mut tx, &mut avoir, id_du_geste(cle, rang)?, &vente_id, &a.ligne_vente_id, a.quantite, &mode_resolution,
            mode_encaissement.as_deref(), &utilisateur_id, &maintenant,
        )?);
    }
    let bilan = if mode_resolution == "echange" {
        vendre_les_articles_pris(
            &mut tx, &mut avoir, &vente_id, &rendues, &pris,
            mode_encaissement.as_deref(), mode_reliquat_positif.as_deref(),
            mode_encaissement_reliquat.as_deref(), &utilisateur_id, &maintenant,
        )?
    } else {
        BilanEchange::default()
    };
    let somme = |f: fn(&LigneRendue) -> i64| rendues.iter().map(f).sum::<i64>();
    let part_especes = somme(|l| l.part_especes);
    // Le plafond de remboursement (C-3) se juge sur le GESTE : chaque
    // article sous le plafond ne fait pas un remboursement permis. Et
    // seulement sur l'argent qui sort (A11).
    let sorties = crate::coeur::annulations::especes_sorties(&mode_resolution, part_especes);
    if sorties > 0 {
        crate::plafonds::exiger_remboursement_sur(&mut tx, sorties)?;
    }
    // D41 : une fois TOUT le geste ecrit — pas article par article, ou
    // un residu solde au premier serait eteint par le suivant.
    let part_creance = somme(|l| l.part_creance);
    if part_creance > 0 {
        crate::creances::solder_residu_sur(&mut tx, &vente_id, &utilisateur_id, &maintenant)?;
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "retours":        rendues.iter().map(|l| l.retour_id.clone()).collect::<Vec<_>>(),
        "montant_credit": somme(|l| l.montant_credit),
        // En echange, la dette qui passe sur la nouvelle vente n'est pas
        // une dette en moins.
        "part_creance":   part_creance - bilan.du,
        "part_client":    somme(|l| l.part_client),
        "part_especes":   part_especes,
        "part_avoir":     somme(|l| l.part_avoir),
        "reliquat":       bilan.reliquat,
        "numero_avoir":   avoir.numero(),
        "numero_facture": bilan.numero_facture,
    }))
}

pub fn lire_avoirs_ouverts_tous_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT av.id, c.nom, c.code, av.montant, av.cree_le
         FROM avoir av
         JOIN client c ON c.id = av.client_id
         WHERE av.statut = 'ouvert' AND av.dossier_id = ?1
         ORDER BY av.cree_le DESC",
        &parametres![dossier],
        |r| {
            Ok(serde_json::json!({
                "id":          r.get::<String>(0)?,
                "client_nom":  r.get::<String>(1)?,
                "client_code": r.get::<String>(2)?,
                "montant":     r.get::<i64>(3)?,
                "cree_le":     r.get::<String>(4)?,
            }))
        },
    )
    .map_err(|e| e.0)
}
