//! Les retours et les avoirs.
//!
//! Trois modes (§6 module-facturation-stock.md) :
//!   - remboursement  : sortie de caisse, stock remonte
//!   - echange        : stock retourné remonte, stock remplacement descend,
//!                      reliquat → remboursement ou avoir si positif,
//!                      complément client si négatif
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

/// L'argent d'une vente : ce qui a ete verse, sous quelle forme, et ce
/// que ses retours ont deja rendu.
pub(crate) fn versements_sur(acces: &mut impl Acces, vente_id: &str) -> Result<crate::coeur::annulations::Versements, String> {
    let p = parametres![vente_id, acces.dossier().to_string()];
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
        )?,
        verse_avoir: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement WHERE vente_id = ?1 AND mode = 'avoir' AND dossier_id = ?2",
            &p,
        )?,
        rembourse: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(mc.montant), 0) AS BIGINT)
             FROM mouvement_caisse mc
             WHERE mc.motif IN ('remboursement','remboursement_reliquat')
               AND mc.dossier_id = ?2
               AND mc.operation_id IN (SELECT id FROM retour WHERE vente_id = ?1)",
            &p,
        )?,
        avoirs_rendus: montant(
            acces,
            "SELECT CAST(COALESCE(SUM(a.montant), 0) AS BIGINT)
             FROM avoir a
             WHERE a.dossier_id = ?2
               AND a.retour_id IN (SELECT id FROM retour WHERE vente_id = ?1)",
            &p,
        )?,
    })
}

/// Ce qu'un retour ferait de l'argent de cette vente : la dette qu'il
/// eteint d'abord, et ce qu'on peut rendre au plus (D72). La fenetre le
/// dit AVANT de confirmer : « Valeur rendue 10 000 F » faisait donner
/// 10 000 F a quelqu'un qui n'avait rien paye.
pub fn lire_argent_du_retour_sur(base: &mut Base, vente_id: String) -> Result<serde_json::Value, String> {
    if statut_de_la_vente_sur(base, &vente_id)?.is_none() {
        return Err("Vente introuvable".to_string());
    }
    let v = versements_sur(base, &vente_id)?;
    let cheques = crate::cheques::en_attente_sur(base, &vente_id)?;
    let en_attente: i64 = cheques.iter().map(|c| c.montant).sum();
    Ok(serde_json::json!({
        "reste_du": v.reste_du(),
        // Sans ce qu'un cheque pas encore encaisse a paye.
        "rendable": (v.plafond_especes() - en_attente).max(0),
        "cheques": cheques.iter().map(|c| serde_json::json!({
            "numero": c.numero, "montant": c.montant, "empeche": c.empeche(),
        })).collect::<Vec<_>>(),
    }))
}

/// D72 : le dernier mot d'un geste de retour, une fois tout ecrit. Il se
/// juge sur ce que la vente a REELLEMENT rendu : remboursement, reliquat
/// d'echange, d'ou qu'ils viennent.
fn exiger_argent_encaisse_sur(tx: &mut impl Acces, vente_id: &str) -> Result<(), String> {
    let edition = crate::edition::lire_sur(tx)?;
    if !edition.simplifie() {
        return Ok(());
    }
    let cheques = crate::cheques::en_attente_sur(tx, vente_id)?;
    let v = versements_sur(tx, vente_id)?;
    let juge = crate::coeur::edition::exiger_argent_encaisse(
        edition, v.verse, v.rembourse, cheques.iter().map(|c| c.montant).sum(),
    );
    // Sans fiche, « attendre qu'il soit Encaissé » n'arriverait jamais.
    match juge {
        Err(_) if cheques.iter().any(|c| c.sans_fiche()) => {
            Err(format!("CHEQUE_NON_ENCAISSE : {}", crate::coeur::edition::cheque_sans_fiche()))
        }
        autre => autre,
    }
}

/// Un retour ou un echange eteint `part` de la dette : un paiement
/// `retour`, sans argent, et le statut qui suit. Le residu (D41) se solde
/// une fois tout le geste ecrit, par l'appelant.
fn eteindre_dette_sur(
    tx: &mut impl Acces, vente_id: &str, part: i64, utilisateur_id: &str, maintenant: &str,
) -> Result<(), String> {
    let dossier = tx.dossier().to_string();
    tx.executer(
        "INSERT INTO paiement
         (id, vente_id, montant, mode, date_paiement,
          auteur_id, cree_le, cree_par, origine, dossier_id)
         VALUES (?1,?2,?3,'retour',?4,?5,?4,?5,'retour',?6)",
        &parametres![uuid::Uuid::new_v4().to_string(), vente_id, part, maintenant, utilisateur_id, dossier.clone()],
    )
    .map_err(|e| e.0)?;
    let v = versements_sur(tx, vente_id)?;
    let actuel = statut_de_la_vente_sur(tx, vente_id)?.unwrap_or_default();
    tx.executer(
        "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
        &parametres![crate::coeur::etats::statut_apres_retour(&actuel, v.total, v.paye), maintenant, vente_id, dossier],
    )
    .map_err(|e| e.0)?;
    Ok(())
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
    // D72 : le dernier verrou. Les modes sont deja juges ; ici, aucun
    // calcul de partage ne peut en creer un quand meme.
    crate::edition::exiger_sans_avoir_sur(acces)?;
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
    /// L'argent recu sur la vente moins deja rembourse, AVANT ce retour.
    plafond_especes: i64,
}

/// Un article qui revient, DANS la transaction de l'appelant : le stock
/// remonte, le retour s'ecrit, la dette s'eteint d'abord (D33), puis le
/// client recoit sa part — en argent ou en avoir selon ce qu'il a verse
/// (D15). En echange, rien ici ne regle la difference : c'est
/// `remplacer_et_regler`, une fois pour tout le geste.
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
    let argent = versements_sur(tx, vente_id)?;
    let reste_du = argent.reste_du();
    let part_creance = if mode_resolution == "echange" { 0 } else { montant_credit.min(reste_du) };

    // Seconde borne : jamais plus que ce que le client a verse.
    let crate::coeur::annulations::Versements {
        verse: verse_reel, verse_avoir, rembourse: rembourse_deja, avoirs_rendus: avoirs_deja_rendus, ..
    } = argent;
    let (plafond_especes, plafond_total) = (argent.plafond_especes(), argent.plafond_total());
    let part_client_brute = montant_credit - part_creance;
    let (part_especes, part_avoir, non_attribue) =
        crate::coeur::calcul::repartir_retour(part_client_brute, plafond_especes, plafond_total);
    let part_client = part_especes + part_avoir;
    // Pas en echange : la valeur repart en marchandise, et ce qui en reste
    // s'impute dans `remplacer_et_regler`.
    if non_attribue > 0 && mode_resolution != "echange" {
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
            mode_resolution,
            montant_credit,
            mode_encaissement.unwrap_or("aucun"),
            utilisateur_id,
            maintenant,
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    // ---- 2 bis. La part qui eteint la dette : un paiement 'retour'.
    if part_creance > 0 {
        eteindre_dette_sur(tx, vente_id, part_creance, utilisateur_id, maintenant)?;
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
        plafond_especes,
    })
}

/// L'echange, une fois pour tout le geste : les articles pris sortent du
/// magasin de la vente (D43, sinon le magasin par defaut), et la
/// difference entre ce qui est rendu et ce qui est pris se regle en UNE
/// fois — le client paie le complement, ou le reliquat eteint d'abord sa
/// dette (A7) et le reste lui revient (argent dans la limite de ce qu'il a
/// verse, sinon avoir). Rend la dette eteinte et le reliquat (positif : au
/// client ; negatif : paye par lui).
#[allow(clippy::too_many_arguments)]
fn remplacer_et_regler(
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
) -> Result<(i64, i64), String> {
    let dossier = tx.dossier().to_string();
    let premier = rendues.first().ok_or_else(|| "Aucun article rendu.".to_string())?;
    let credit: i64 = rendues.iter().map(|l| l.montant_credit).sum();

    let depot_remplacement: String = match tx
        .lire_une(
            "SELECT id FROM depot WHERE id = ?1 AND actif = 1 AND dossier_id = ?2",
            &parametres![premier.depot_source_id.clone(), dossier.clone()],
            |r| r.get::<String>(0),
        )
        .ok()
        .flatten()
    {
        Some(id) => id,
        None => tx
            .lire_une(
                "SELECT id FROM depot WHERE est_defaut = 1 AND actif = 1
                 AND dossier_id = ?1 LIMIT 1",
                &parametres![dossier.clone()],
                |r| r.get::<String>(0),
            )
            .ok()
            .flatten()
            .ok_or_else(|| {
                "Aucun magasin actif pour sortir le remplacement. \
                 Vérifier Paramètres → Magasins."
                    .to_string()
            })?,
    };

    let mut montant_pris: i64 = 0;
    for p in pris {
        if p.quantite <= 0.0 {
            return Err("La quantité prise en échange doit être positive".to_string());
        }
        let (facteur_remp, prix_remp): (f64, i64) = tx
            .lire_une(
                "SELECT u.facteur, u.prix_reference FROM unite_vente u WHERE u.id = ?1",
                &parametres![p.unite_vente_id.clone()],
                |r| Ok((r.get::<f64>(0)?, r.get::<i64>(1)?)),
            )
            .map_err(|e| e.0)?
            .ok_or_else(|| "Unité de remplacement introuvable".to_string())?;
        tx.executer(
            "INSERT INTO mouvement_stock
             (id, article_id, depot_id, type_mouvement, quantite_delta,
              operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1, ?2, ?3, 'echange', ?4, ?5, ?6, ?7, ?7, ?6, 'app', ?8)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                p.article_id.clone(),
                depot_remplacement.clone(),
                -(p.quantite * facteur_remp),
                premier.retour_id.clone(),
                utilisateur_id,
                maintenant,
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
        montant_pris += (prix_remp as f64 * p.quantite).round() as i64;
    }

    let mut reliquat = credit - montant_pris;
    let mut part_dette = 0;
    if reliquat > 0 {
        part_dette = reliquat.min(versements_sur(tx, vente_id)?.reste_du());
        if part_dette > 0 {
            eteindre_dette_sur(tx, vente_id, part_dette, utilisateur_id, maintenant)?;
            reliquat -= part_dette;
        }
    }
    // Le reliquat en avoir se porte sur la piece AVC article par article,
    // au prorata de ce que chacun a rendu.
    let en_avoir = |tx: &mut _, avoir: &mut AvoirDuRetour, total: i64| -> Result<(), String> {
        let poids: Vec<i64> = rendues.iter().map(|l| l.montant_credit).collect();
        for (l, part) in rendues.iter().zip(crate::coeur::calcul::repartir_au_prorata(total, &poids)) {
            if part > 0 {
                creer_avoir_client_sur(
                    tx, avoir, &l.client_id, &l.retour_id, part, maintenant,
                    &l.article_id, &l.unite_vente_id, l.quantite, utilisateur_id,
                )?;
            }
        }
        Ok(())
    };

    if reliquat > 0 {
        match mode_reliquat_positif {
            // Le client de passage D'ABORD : la branche par defaut est
            // l'avoir, qu'il ne peut pas recevoir.
            Some("remboursement") | None if premier.client_generique => {
                enregistrer_sortie_caisse_sur(
                    tx, reliquat, mode_encaissement_reliquat.unwrap_or("especes"),
                    &premier.retour_id, "remboursement_reliquat", utilisateur_id, maintenant,
                )?;
            }
            _ if premier.client_generique => {
                return Err("Pas d'avoir pour un client comptant. \
                            Le reliquat doit être remboursé."
                    .to_string());
            }
            Some("remboursement") => {
                // Jamais plus d'especes que d'argent recu : la part payee
                // par avoir revient en avoir (D15).
                let (en_especes, part_en_avoir, _) = crate::coeur::calcul::repartir_retour(
                    reliquat, premier.plafond_especes, reliquat.max(premier.plafond_especes));
                if en_especes > 0 {
                    enregistrer_sortie_caisse_sur(
                        tx, en_especes, mode_encaissement_reliquat.unwrap_or("especes"),
                        &premier.retour_id, "remboursement_reliquat", utilisateur_id, maintenant,
                    )?;
                }
                if part_en_avoir > 0 {
                    en_avoir(tx, avoir, part_en_avoir)?;
                }
            }
            _ => en_avoir(tx, avoir, reliquat)?,
        }
    } else if reliquat < 0 {
        // Le client paie la difference : entree reelle.
        let sid = crate::caisses::exiger_sur(tx, None)?;
        tx.executer(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif,
              operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1, ?2, 'entree', ?3, ?4, 'complement_echange',
                     ?5, ?6, ?6, ?7, 'app', ?8)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                sid,
                mode_encaissement.unwrap_or("especes"),
                -reliquat,
                premier.retour_id.clone(),
                maintenant,
                utilisateur_id,
                dossier
            ],
        )
        .map_err(|e| e.0)?;
    }
    Ok((part_dette, reliquat))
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
    let mode_reliquat_positif =
        crate::coeur::edition::mode_du_reliquat(crate::edition::lire_sur(base)?, &mode_resolution, mode_reliquat_positif)?;
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let utilisateur_id = id_utilisateur_courant_sur(&mut tx);
    let maintenant = maintenant_iso();
    let mut avoir = AvoirDuRetour::default();
    exiger_retournable_sur(&mut tx, &vente_id)?;

    let l = retourner_une_ligne(
        &mut tx, &mut avoir, uuid::Uuid::new_v4().to_string(), &vente_id, &ligne_vente_id, quantite, &mode_resolution,
        mode_encaissement.as_deref(), &utilisateur_id, &maintenant,
    )?;
    let mut part_creance = l.part_creance;
    if mode_resolution == "echange" {
        if let (Some(article_id), Some(unite_vente_id), Some(quantite)) =
            (article_remplacement_id, unite_remplacement_id, quantite_remplacement)
        {
            part_creance += remplacer_et_regler(
                &mut tx, &mut avoir, &vente_id, std::slice::from_ref(&l),
                &[ArticlePris { article_id, unite_vente_id, quantite }],
                mode_encaissement.as_deref(), mode_reliquat_positif.as_deref(),
                mode_encaissement_reliquat.as_deref(), &utilisateur_id, &maintenant,
            )?
            .0;
        }
    }
    exiger_argent_encaisse_sur(&mut tx, &vente_id)?;
    // D41 : le retour qui eteint la dette a 5 F pres la solde ici.
    if part_creance > 0 {
        crate::creances::solder_residu_sur(&mut tx, &vente_id, &utilisateur_id, &maintenant)?;
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "retour_id":      l.retour_id,
        "montant_credit": l.montant_credit,
        "part_creance":   part_creance,
        "part_client":    l.part_client,
        "part_especes":   l.part_especes,
        "part_avoir":     l.part_avoir,
        "numero_avoir":   avoir.numero(),
    }))
}

/// Le retour de PLUSIEURS articles d'une vente, en un geste : la fenetre
/// de retour coche les articles (et, en echange, ce que le client prend).
/// Tout ou rien — un article refuse (trop rendu, caisse fermee, plafond)
/// n'en laisse aucun derriere lui. Une seule piece AVC pour le geste ;
/// la difference d'un echange se regle une fois. Nee sur `Base` (D22) :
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
    enregistrer_retour_et_cheque_sur_base(
        base, cle, vente_id, articles, mode_resolution, mode_encaissement, pris,
        mode_reliquat_positif, mode_encaissement_reliquat, false,
    )
}

/// Le meme, et `rendre_cheque` (D72) : tout est rapporte, le client reprend
/// aussi son cheque, que la banque n'a pas encore vu.
#[allow(clippy::too_many_arguments)]
pub fn enregistrer_retour_et_cheque_sur_base(
    base: &mut Base,
    cle: Option<String>,
    vente_id: String,
    articles: Vec<ArticleRendu>,
    mode_resolution: String,
    mode_encaissement: Option<String>,
    pris: Vec<ArticlePris>,
    mode_reliquat_positif: Option<String>,
    mode_encaissement_reliquat: Option<String>,
    rendre_cheque: bool,
) -> Result<serde_json::Value, String> {
    let Some(cle) = crate::utils::cle_de_geste(cle, "de retour")? else {
        return ecrire_retour_groupe_sur_base(
            base, &uuid::Uuid::new_v4().to_string(), vente_id, articles, mode_resolution, mode_encaissement,
            pris, mode_reliquat_positif, mode_encaissement_reliquat, rendre_cheque,
        );
    };
    let deja = |base: &mut Base| retour_deja_enregistre_sur(base, &cle, &vente_id, &articles, &mode_resolution, &pris);
    if let Some(r) = deja(base)? {
        return Ok(r);
    }
    let refus = match ecrire_retour_groupe_sur_base(
        base, &cle, vente_id.clone(), articles.clone(), mode_resolution.clone(), mode_encaissement, pris.clone(),
        mode_reliquat_positif, mode_encaissement_reliquat, rendre_cheque,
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
    let mut meme_geste = mode == mode_resolution
        && rendus.len() == articles.len()
        && rendus.iter().zip(articles).all(|(l, a)| l.0 == a.ligne_vente_id && pareil(l.1, a.quantite));
    if meme_geste && mode == "echange" {
        let mut demandes: Vec<(String, f64)> = Vec::new();
        for p in pris {
            let facteur = base
                .lire_une("SELECT facteur FROM unite_vente WHERE id = ?1", &parametres![p.unite_vente_id.clone()], |r| r.get::<f64>(0))
                .map_err(|e| e.0)?
                .unwrap_or(0.0);
            demandes.push((p.article_id.clone(), p.quantite * facteur));
        }
        let mut sortis: Vec<(String, f64)> = base
            .lire_plusieurs(
                "SELECT article_id, -quantite_delta FROM mouvement_stock
                 WHERE operation_id = ?1 AND type_mouvement = 'echange' AND dossier_id = ?2",
                &parametres![cle, dossier.clone()],
                |r| Ok((r.get::<String>(0)?, r.get::<f64>(1)?)),
            )
            .map_err(|e| e.0)?;
        let ordre = |v: &mut Vec<(String, f64)>| v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        ordre(&mut demandes);
        ordre(&mut sortis);
        meme_geste = demandes.len() == sortis.len()
            && demandes.iter().zip(&sortis).all(|(a, b)| a.0 == b.0 && pareil(a.1, b.1));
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
    for id in &ids {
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
                    "SELECT piece_id FROM avoir WHERE retour_id = ?1 AND dossier_id = ?2",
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
         WHERE vente_id = ?1 AND mode = 'retour' AND date_paiement = ?2 AND dossier_id = ?3",
        &parametres![vente_id, date.clone(), dossier.clone()],
    )?;
    let cheques_rendus = crate::cheques::rendus_sur(base, vente_id, Some(&date))?;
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
    let echange = mode == "echange";
    Ok(Some(serde_json::json!({
        "retours":          ids,
        "montant_credit":   rendus.iter().map(|l| l.3).sum::<i64>(),
        "part_creance":     part_creance,
        "part_client":      rembourse + if echange { 0 } else { en_avoir },
        "part_especes":     rembourse,
        "part_avoir":       if echange { 0 } else { en_avoir },
        "reliquat":         if echange { reliquat_rendu + en_avoir - complement } else { 0 },
        "numero_avoir":     numero,
        "cheques_rendus":   dire_cheques(&cheques_rendus),
        "deja_enregistree": true,
    })))
}

fn dire_cheques(l: &[(String, i64)]) -> Vec<serde_json::Value> {
    l.iter().map(|(numero, montant)| serde_json::json!({ "numero": numero, "montant": montant })).collect()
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
    rendre_cheque: bool,
) -> Result<serde_json::Value, String> {
    let lignes: Vec<&str> = articles.iter().map(|a| a.ligne_vente_id.as_str()).collect();
    crate::coeur::pieces::verifier_retour_groupe(&lignes, &mode_resolution, pris.len())?;
    crate::coeur::saisie::verifier_retour(&mode_resolution, &[mode_encaissement.as_deref(), mode_encaissement_reliquat.as_deref()])?;
    let mode_reliquat_positif =
        crate::coeur::edition::mode_du_reliquat(crate::edition::lire_sur(base)?, &mode_resolution, mode_reliquat_positif)?;

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let utilisateur_id = id_utilisateur_courant_sur(&mut tx);
    let maintenant = maintenant_iso();
    let mut avoir = AvoirDuRetour::default();
    exiger_retournable_sur(&mut tx, &vente_id)?;
    let mut cheques_rendus: Vec<(String, i64)> = Vec::new();
    if rendre_cheque {
        if mode_resolution != "remboursement" || !crate::edition::lire_sur(&mut tx)?.simplifie() {
            return Err("Le chèque ne se rend qu'avec un remboursement, dans Gescom simplifié.".to_string());
        }
        cheques_rendus = crate::cheques::rendre_au_client_sur(&mut tx, &vente_id, &maintenant)?;
    }

    let mut rendues = Vec::with_capacity(articles.len());
    for (rang, a) in articles.iter().enumerate() {
        rendues.push(retourner_une_ligne(
            &mut tx, &mut avoir, id_du_geste(cle, rang)?, &vente_id, &a.ligne_vente_id, a.quantite, &mode_resolution,
            mode_encaissement.as_deref(), &utilisateur_id, &maintenant,
        )?);
    }
    let (part_dette, reliquat) = if mode_resolution == "echange" {
        remplacer_et_regler(
            &mut tx, &mut avoir, &vente_id, &rendues, &pris,
            mode_encaissement.as_deref(), mode_reliquat_positif.as_deref(),
            mode_encaissement_reliquat.as_deref(), &utilisateur_id, &maintenant,
        )?
    } else {
        (0, 0)
    };
    let somme = |f: fn(&LigneRendue) -> i64| rendues.iter().map(f).sum::<i64>();
    let part_especes = somme(|l| l.part_especes);
    // Le plafond de remboursement (C-3) se juge sur le GESTE : chaque
    // article sous le plafond ne fait pas un remboursement permis. Et
    // seulement sur l'argent qui sort (A11).
    // Un cheque rendu compte aussi : c'est de l'argent qui quitte la caisse.
    let sorties = crate::coeur::annulations::especes_sorties(&mode_resolution, part_especes)
        + cheques_rendus.iter().map(|c| c.1).sum::<i64>();
    if sorties > 0 {
        crate::plafonds::exiger_remboursement_sur(&mut tx, sorties)?;
    }
    exiger_argent_encaisse_sur(&mut tx, &vente_id)?;
    // Le cheque rendu, la vente ne doit plus rien : sinon le client part
    // avec son cheque ET une partie de la marchandise.
    if rendre_cheque {
        let v = versements_sur(&mut tx, &vente_id)?;
        if crate::coeur::calcul::reste_exigible(v.total, v.paye) > 0 {
            return Err("Le chèque ne se rend que si toute la marchandise revient.".to_string());
        }
        // Le cheque contre-passe avait rouvert la facture : soldee, elle
        // ne revient pas dans les impayes.
        let dossier = tx.dossier().to_string();
        tx.executer(
            "UPDATE piece_commerciale SET statut = 'paye', modifie_le = ?1
             WHERE id = (SELECT piece_id FROM vente WHERE id = ?2 AND dossier_id = ?3)
               AND statut = 'emis' AND dossier_id = ?3",
            &parametres![maintenant.clone(), vente_id.clone(), dossier],
        )
        .map_err(|e| e.0)?;
    }
    // D41 : une fois TOUT le geste ecrit — pas article par article, ou
    // un residu solde au premier serait eteint par le suivant.
    let part_creance = somme(|l| l.part_creance) + part_dette;
    if part_creance > 0 {
        crate::creances::solder_residu_sur(&mut tx, &vente_id, &utilisateur_id, &maintenant)?;
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "retours":        rendues.iter().map(|l| l.retour_id.clone()).collect::<Vec<_>>(),
        "montant_credit": somme(|l| l.montant_credit),
        "part_creance":   part_creance,
        "part_client":    somme(|l| l.part_client),
        "part_especes":   part_especes,
        "part_avoir":     somme(|l| l.part_avoir),
        "reliquat":       reliquat,
        "numero_avoir":   avoir.numero(),
        "cheques_rendus": dire_cheques(&cheques_rendus),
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
