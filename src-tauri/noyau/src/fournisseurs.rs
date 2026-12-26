//! Fournisseurs — liste, création, stock, fiche détail.
//!
//! ## Annuler un paiement fournisseur
//!
//! Symetrique de `creances::annuler_reglement`, et pour la meme raison :
//! on se trompe aussi en payant un fournisseur — mauvais montant, mauvais
//! fournisseur, versement saisi deux fois. Sans cette commande, la seule
//! issue etait de saisir un paiement negatif a la main, qui ne laisse
//! aucune trace de la correction.
//!
//! Le sens de caisse est INVERSE du cote client : annuler un versement au
//! fournisseur fait RENTRER l'argent dans le tiroir. La decision, elle,
//! est la meme et vient du meme endroit (coeur::calcul).

use crate::utils::maintenant_iso;

// `fournisseur`, `piece_commerciale`, `ligne_piece`,
// `paiement_fournisseur`, `mouvement_stock`, `stock_depot`, `journal`
// sont cloisonnes. La dette se lit dans `paiement_fournisseur`, jamais
// dans un statut (D36), par facture puis additionnee (D41).

use crate::base::{Acces, Base};
use crate::parametres;

/// Le total du (FAF) moins les avoirs non rembourses (D9), tel que
/// deux ecrans le lisent. Une facture annulee en sort, et ce qui a ete
/// paye dessus aussi (`paiement_fournisseur`, plus bas) : c'est son avoir
/// qui porte ce que le fournisseur doit (D63).
const DETTE_PIECES: &str = "
    CAST(COALESCE(
      (SELECT COALESCE(SUM(
         CASE pc.type_piece
           WHEN 'facture_fournisseur' THEN lp.montant_ht + lp.montant_tva
           WHEN 'avoir_fournisseur'   THEN
                CASE WHEN pc.statut = 'paye' THEN 0
                     ELSE -(lp.montant_ht + lp.montant_tva) END
           ELSE 0 END), 0)
       FROM piece_commerciale pc
       JOIN ligne_piece lp ON lp.piece_id = pc.id
       WHERE pc.tiers_type = 'fournisseur'
         AND pc.tiers_id = f.id
         AND pc.type_piece IN ('facture_fournisseur','avoir_fournisseur')
         AND pc.statut NOT IN ('annule', 'brouillon')), 0) AS BIGINT)";

pub fn lire_fournisseurs_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT id, nom, telephone, adresse, est_voisin, est_generique
         FROM fournisseur WHERE dossier_id = ?1 ORDER BY nom",
        &parametres![dossier],
        |r| {
            Ok(serde_json::json!({
                "id":         r.get::<String>(0)?,
                "nom":        r.get::<String>(1)?,
                "telephone":  r.get::<Option<String>>(2)?,
                "adresse":    r.get::<Option<String>>(3)?,
                "est_voisin": r.get::<i64>(4)? != 0,
                // Le « Fournisseur divers » : comptant seulement (25/09).
                "est_generique": r.get::<i64>(5)? != 0,
            }))
        },
    )
    .map_err(|e| e.0)
}

pub fn lire_fournisseurs_avec_dettes_sur_base(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        &format!(
            "SELECT f.id, f.nom, f.telephone, {DETTE_PIECES},
                    CAST(COALESCE((SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                                   WHERE pf.fournisseur_id = f.id AND NOT EXISTS (SELECT 1 FROM piece_commerciale pa WHERE pa.id = pf.piece_id AND pa.statut = 'annule')), 0) AS BIGINT)
             FROM fournisseur f
             WHERE f.dossier_id = ?1
             ORDER BY f.nom"
        ),
        &parametres![dossier],
        |r| {
            let total_achats: i64 = r.get::<i64>(3)?;
            let total_paye: i64 = r.get::<i64>(4)?;
            Ok(serde_json::json!({
                "id":           r.get::<String>(0)?,
                "nom":          r.get::<String>(1)?,
                "telephone":    r.get::<Option<String>>(2)?,
                "total_achats": total_achats,
                "total_paye":   total_paye,
                "dette":        (total_achats - total_paye).max(0),
            }))
        },
    )
    .map_err(|e| e.0)
}

pub fn creer_fournisseur_sur_base(
    base: &mut Base,
    nom: String,
    telephone: Option<String>,
    adresse: Option<String>,
    nif: Option<String>,
    email: Option<String>,
    est_voisin: Option<bool>,
    forcer: bool,
) -> Result<serde_json::Value, String> {
    // D44 : un nom, pas un NIF deja connu, un homonyme confirme.
    let vide = |o: Option<String>| o.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let (telephone, adresse, nif, email) = (vide(telephone), vide(adresse), vide(nif), vide(email));
    let nom = crate::fournisseurs_csv::juger_saisie_sur(base, &nom, nif.as_deref(), None, forcer)?;
    let dossier = base.dossier().to_string();
    let id = uuid::Uuid::new_v4().to_string();
    let now = maintenant_iso();
    base.executer(
        "INSERT INTO fournisseur
         (id, nom, telephone, adresse, nif, email, est_voisin, cree_le, modifie_le, dossier_id)
         VALUES (?1,?2,CAST(?3 AS TEXT),CAST(?4 AS TEXT),CAST(?5 AS TEXT),CAST(?6 AS TEXT),?7,?8,?8,?9)",
        &parametres![id.clone(), nom.clone(), telephone, adresse, nif, email, est_voisin.unwrap_or(false) as i64, now, dossier],
    )
    .map_err(|e| e.0)?;
    Ok(serde_json::json!({"id": id, "nom": nom}))
}

/// Modifie les coordonnees d'un fournisseur.
///
/// `est_voisin` en fait partie : c'est un fait qui change (un
/// fournisseur de depannage devient un fournisseur regulier), pas une
/// donnee figee a la creation.
#[allow(clippy::too_many_arguments)]
pub fn modifier_fournisseur_sur_base(
    base: &mut Base,
    fournisseur_id: String,
    nom: String,
    telephone: Option<String>,
    adresse: Option<String>,
    nif: Option<String>,
    email: Option<String>,
    est_voisin: Option<bool>,
    forcer: bool,
) -> Result<(), String> {
    if nom.trim().is_empty() {
        return Err("Le nom est obligatoire".to_string());
    }
    // D44 : pas le NIF d'un autre ; un homonyme confirme.
    let nom = crate::fournisseurs_csv::juger_saisie_sur(
        base,
        &nom,
        nif.as_deref().filter(|s| !s.trim().is_empty()),
        Some(&fournisseur_id),
        forcer,
    )?;
    // Comme le client generique : le « Fournisseur divers » ne se
    // modifie pas, l'ecran Achats le nomme par sa constante.
    crate::coeur::tiers::refuser_si_fournisseur_divers(
        crate::achats::est_fournisseur_divers_sur(base, &fournisseur_id)?,
        "modifier sa fiche",
    )?;
    let dossier = base.dossier().to_string();
    let vide = |o: Option<String>| o.filter(|s| !s.trim().is_empty());
    // Lot D.9 : ses pieces emises gardent le nom sous lequel elles l'ont
    // ete (comme le client, D35). Fige puis renomme dans une transaction :
    // un fournisseur introuvable ne laisse rien d'ecrit.
    let mut tx = base.transaction().map_err(|e| e.0)?;
    figer_noms_sur(&mut tx, &fournisseur_id)?;
    let modifiees = tx
        .executer(
            "UPDATE fournisseur
             SET nom = ?1, telephone = CAST(?2 AS TEXT), adresse = CAST(?3 AS TEXT),
                 nif = CAST(?4 AS TEXT), email = CAST(?5 AS TEXT),
                 est_voisin = ?6, modifie_le = ?7
             WHERE id = ?8 AND dossier_id = ?9",
            &parametres![
                nom.trim(), vide(telephone), vide(adresse), vide(nif), vide(email),
                est_voisin.unwrap_or(false) as i64, maintenant_iso(), fournisseur_id, dossier
            ],
        )
        .map_err(|e| e.0)?;
    if modifiees == 0 {
        return Err("Fournisseur introuvable".to_string());
    }
    tx.valider().map_err(|e| e.0)?;
    Ok(())
}

/// Lot D.9 — le nom fige des pieces d'un fournisseur, comme celui des
/// pieces d'un client (D35, `passage::figer_noms_sur`) : avant de
/// renommer la fiche, le nom EN COURS est ecrit sur ses pieces emises qui
/// n'en portent pas encore. Figer au renommage revient a figer a
/// l'emission : jusque-la, les deux noms sont les memes. Les brouillons
/// suivent la fiche (ils ne sont pas emis). La lecture d'une piece rend
/// ensuite `COALESCE(tiers_nom, nom du fournisseur)`.
pub fn figer_noms_sur(acces: &mut impl Acces, fournisseur_id: &str) -> Result<(), String> {
    let dossier = acces.dossier().to_string();
    acces
        .executer(
            "UPDATE piece_commerciale
             SET tiers_nom = (SELECT f.nom FROM fournisseur f WHERE f.id = ?1 AND f.dossier_id = ?2)
             WHERE tiers_type = 'fournisseur' AND tiers_id = ?1 AND dossier_id = ?2
               AND tiers_nom IS NULL AND statut <> 'brouillon'",
            &parametres![fournisseur_id.to_string(), dossier],
        )
        .map(|_| ())
        .map_err(|e| e.0)
}

/// Ce qu'une piece fournisseur doit encore : une FAF son reste, un AVF
/// non rembourse son montant en negatif, un AVF rembourse rien.
fn du_de(type_piece: &str, statut: &str, montant: i64, paye: i64) -> i64 {
    if type_piece == "avoir_fournisseur" {
        -crate::coeur::calcul::credit_avoir_fournisseur(&statut, montant)
    } else {
        crate::coeur::calcul::reste_exigible(montant, paye)
    }
}

/// Etat de la dette envers UN fournisseur — le releve qu'on lui oppose.
///
/// D9 : dette = SUM(FAF) − SUM(AVF non payes) − paiements. D36 : elle se
/// lit dans `paiement_fournisseur`, jamais dans le statut de la piece.
/// Un statut 'paye' pose sans ecriture de paiement laisserait le releve
/// annoncer une dette soldee qui ne l'est pas.
///
/// Une facture encore en brouillon n'a produit ni dette ni stock
/// (`achats::valider_facture_fournisseur`) : elle ne figure nulle part
/// ou la dette se lit ou se repartit.
pub fn lire_etat_dette_fournisseur_sur_base(base: &mut Base, fournisseur_id: String) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let tiers = base
        .lire_une(
            "SELECT nom, telephone, adresse FROM fournisseur WHERE id = ?1 AND dossier_id = ?2",
            &parametres![fournisseur_id.clone(), dossier.clone()],
            |r| {
                Ok(serde_json::json!({
                    "nom":       r.get::<String>(0)?,
                    "code":      "",
                    "telephone": r.get::<Option<String>>(1)?,
                    "adresse":   r.get::<Option<String>>(2)?,
                }))
            },
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Fournisseur introuvable".to_string())?;

    let lignes: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT pc.date_piece, pc.numero, pc.type_piece, pc.statut,
                    CAST(COALESCE(SUM(lp.montant_ht + lp.montant_tva), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                                   WHERE pf.piece_id = pc.id), 0) AS BIGINT)
             FROM piece_commerciale pc
             JOIN ligne_piece lp ON lp.piece_id = pc.id
             WHERE pc.tiers_type = 'fournisseur' AND pc.tiers_id = ?1
               AND pc.type_piece IN ('facture_fournisseur','avoir_fournisseur')
               AND pc.statut NOT IN ('annule', 'brouillon')
               AND pc.dossier_id = ?2
             GROUP BY pc.id, pc.date_piece, pc.numero, pc.type_piece, pc.statut
             ORDER BY pc.date_piece",
            &parametres![fournisseur_id, dossier],
            |r| {
                let type_piece: String = r.get::<String>(2)?;
                let statut: String = r.get::<String>(3)?;
                let montant: i64 = r.get::<i64>(4)?;
                let paye: i64 = r.get::<i64>(5)?;
                let avoir = type_piece == "avoir_fournisseur";
                Ok(serde_json::json!({
                    "date":   r.get::<String>(0)?,
                    "numero": r.get::<String>(1)?,
                    "type":   if avoir { "Avoir" } else { "Facture" },
                    "total":  montant,
                    "paye":   paye,
                    "reste":  du_de(&type_piece, &statut, montant, paye),
                }))
            },
        )
        .map_err(|e| e.0)?
        .into_iter()
        // Les pieces soldees ne figurent pas : le releve dit ce qui reste.
        .filter(|l| l["reste"].as_i64().unwrap_or(0) != 0)
        .collect();
    let total_du: i64 = lignes.iter().filter_map(|l| l["reste"].as_i64()).sum();
    Ok(serde_json::json!({
        "tiers":    tiers,
        "lignes":   lignes,
        "total_du": total_du.max(0),
        "avoirs":   0,
        "net_du":   total_du.max(0),
        "societe":  crate::creances::societe_sur(base),
    }))
}

/// Etat GLOBAL des dettes — un fournisseur par ligne.
///
/// D9/D36 : la dette se lit dans `paiement_fournisseur`, jamais dans le
/// statut. Le reste se calcule PAR FACTURE puis s'additionne, pour la
/// meme raison que cote client (seuil de solde, D41).
pub fn lire_etat_dettes_global_sur_base(base: &mut Base) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let pieces: Vec<(String, String, Option<String>, i64)> = base
        .lire_plusieurs(
            "SELECT f.id, f.nom, f.telephone, pc.type_piece, pc.statut,
                    CAST(COALESCE(SUM(lp.montant_ht + lp.montant_tva), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                                   WHERE pf.piece_id = pc.id), 0) AS BIGINT)
             FROM piece_commerciale pc
             JOIN fournisseur f ON f.id = pc.tiers_id
             JOIN ligne_piece lp ON lp.piece_id = pc.id
             WHERE pc.tiers_type = 'fournisseur'
               AND pc.type_piece IN ('facture_fournisseur','avoir_fournisseur')
               AND pc.statut NOT IN ('annule', 'brouillon')
               AND pc.dossier_id = ?1
             GROUP BY pc.id, f.id, f.nom, f.telephone, pc.type_piece, pc.statut, pc.date_piece
             ORDER BY f.nom, pc.date_piece",
            &parametres![dossier],
            |r| {
                let type_piece: String = r.get::<String>(3)?;
                let statut: String = r.get::<String>(4)?;
                let montant: i64 = r.get::<i64>(5)?;
                let paye: i64 = r.get::<i64>(6)?;
                Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<Option<String>>(2)?, du_de(&type_piece, &statut, montant, paye)))
            },
        )
        .map_err(|e| e.0)?;

    let mut par_f: Vec<(String, String, Option<String>, i64, i64)> = Vec::new();
    for (id, nom, tel, du) in pieces {
        if du == 0 {
            continue;
        }
        match par_f.iter_mut().find(|l| l.0 == id) {
            Some(l) => {
                if du > 0 {
                    l.3 += 1;
                }
                l.4 += du;
            }
            None => par_f.push((id, nom, tel, if du > 0 { 1 } else { 0 }, du)),
        }
    }
    par_f.retain(|l| l.4 > 0);
    par_f.sort_by(|a, b| b.4.cmp(&a.4));
    let total_general: i64 = par_f.iter().map(|l| l.4).sum();
    let lignes: Vec<serde_json::Value> = par_f
        .into_iter()
        .map(|(_, nom, tel, nb, du)| serde_json::json!({ "nom": nom, "code": "", "telephone": tel, "nb": nb, "total_du": du }))
        .collect();
    Ok(serde_json::json!({
        "lignes":        lignes,
        "total_general": total_general,
        "societe":       crate::creances::societe_sur(base),
    }))
}

fn depot_ou_defaut(acces: &mut impl Acces, depot_id: Option<String>) -> Result<String, String> {
    match depot_id {
        Some(d) if !d.is_empty() => Ok(d),
        _ => {
            let dossier = acces.dossier().to_string();
            acces
                .lire_une(
                    "SELECT id FROM depot WHERE est_defaut = 1 AND dossier_id = ?1 LIMIT 1",
                    &parametres![dossier],
                    |r| r.get::<String>(0),
                )
                .map_err(|e| e.0)?
                .ok_or_else(|| "Aucun magasin par défaut configuré".to_string())
        }
    }
}

/// Une entree de marchandise SANS facture (D42) : ni dette, ni caisse.
pub fn enregistrer_entree_stock_sur_base(
    base: &mut Base,
    article_id: String,
    depot_id: Option<String>,
    quantite: f64,
    prix_achat: Option<i64>,
    fournisseur_id: Option<String>,
    utilisateur_role: Option<String>,
) -> Result<(), String> {
    crate::coeur::saisie::verifier_ligne(quantite, 1.0, prix_achat.unwrap_or(0))?;
    let dossier = base.dossier().to_string();
    let now = maintenant_iso();
    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur = crate::argent::id_utilisateur_par_role_sur(base, role);
    let depot_id = depot_ou_defaut(base, depot_id)?;
    base.executer(
        "INSERT INTO mouvement_stock
         (id, article_id, depot_id, type_mouvement, quantite_delta,
          operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine,
          fournisseur_id, prix_achat_unitaire, dossier_id)
         VALUES (?1,?2,?3,'entree',?4,?5,?6,?7,?7,?6,'app',CAST(?8 AS TEXT),CAST(?9 AS BIGINT),?10)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), article_id.clone(), depot_id, quantite,
            uuid::Uuid::new_v4().to_string(), auteur, now, fournisseur_id, prix_achat, dossier
        ],
    )
    .map_err(|e| e.0)?;
    if let Some(px) = prix_achat {
        let _ = base.executer(
            "UPDATE article SET dernier_prix_achat = ?1 WHERE id = ?2",
            &parametres![px, article_id],
        );
    }
    Ok(())
}

/// Rend au fournisseur une marchandise entrée SANS facture.
///
/// ## Pourquoi ce n'est pas un avoir
///
/// `enregistrer_retour_fournisseur` crée une pièce AVF qui vient en
/// déduction de la dette. C'est juste quand la marchandise a été
/// facturée : on doit moins puisqu'on rend une partie.
///
/// Une marchandise entrée par `enregistrer_entree_stock` n'a jamais été
/// facturée — D42, l'entrée n'est pas un achat, elle ne crée ni dette
/// ni mouvement de caisse. Lui fabriquer un avoir créerait un CRÉDIT
/// chez un fournisseur à qui l'on ne doit rien, et `lire_etat_dettes_global`
/// le déduirait d'autres factures. On aurait inventé de l'argent.
///
/// Le retour d'une entrée sans facture est donc, symétriquement, une
/// simple sortie de stock : pas de pièce, pas de dette, pas de caisse.
/// C'est le cas du dépannage entre voisins — on emprunte dix sacs au
/// magasin d'à côté un vendredi, on les rend le lundi.
///
/// ## Pas de reliquat
///
/// Contrairement au retour sur facture, rien ne limite à « ce qui reste
/// de cette entrée-là » : une entrée sans facture n'a aucun document
/// que le commerçant puisse rouvrir pour vérifier. Le seul plafond qui
/// ait un sens est le stock réellement présent.
pub fn enregistrer_retour_sans_facture_sur_base(
    base: &mut Base,
    article_id: String,
    depot_id: Option<String>,
    quantite: f64,
    fournisseur_id: Option<String>,
    motif: Option<String>,
    utilisateur_role: Option<String>,
) -> Result<(), String> {
    if !quantite.is_finite() || quantite <= 0.0 {
        return Err("La quantité à rendre doit être positive.".to_string());
    }
    let dossier = base.dossier().to_string();
    let now = maintenant_iso();
    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur = crate::argent::id_utilisateur_par_role_sur(base, role);
    let depot_id = depot_ou_defaut(base, depot_id)?;

    let dispo: f64 = base
        .lire_une(
            "SELECT COALESCE(quantite, 0) FROM stock_depot
             WHERE article_id = ?1 AND depot_id = ?2 AND dossier_id = ?3",
            &parametres![article_id.clone(), depot_id.clone(), dossier.clone()],
            |r| r.get::<f64>(0),
        )
        .ok()
        .flatten()
        .unwrap_or(0.0);
    if quantite > dispo {
        let nom: String = base
            .lire_une("SELECT nom FROM article WHERE id = ?1", &parametres![article_id.clone()], |r| r.get::<String>(0))
            .ok()
            .flatten()
            .unwrap_or_else(|| "cet article".to_string());
        return Err(format!(
            "Stock insuffisant pour « {nom} » : {dispo} disponible(s), {quantite} demandé(s)."
        ));
    }

    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "INSERT INTO mouvement_stock
         (id, article_id, depot_id, type_mouvement, quantite_delta,
          operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine,
          fournisseur_id, dossier_id)
         VALUES (?1,?2,?3,'retour_fournisseur',?4,?5,?6,?7,?7,?6,'app',CAST(?8 AS TEXT),?9)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), article_id.clone(), depot_id.clone(), -quantite,
            uuid::Uuid::new_v4().to_string(), auteur.clone(), now.clone(), fournisseur_id.clone(), dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    // Le journal est la seule trace : le motif y est conserve.
    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'retour_sans_facture','article',?2,?3,?4,'app',?5,?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), article_id, auteur,
            serde_json::json!({
                "quantite": quantite, "depot_id": depot_id,
                "fournisseur_id": fournisseur_id, "motif": motif,
            })
            .to_string(),
            now, dossier
        ],
    );
    tx.valider().map_err(|e| e.0)
}

pub fn enregistrer_ajustement_inventaire_sur_base(
    base: &mut Base,
    article_id: String,
    depot_id: String,
    quantite_reelle: f64,
    motif: Option<String>,
    utilisateur_role: Option<String>,
) -> Result<(), String> {
    // D36 : un article qui ne suit pas son stock ne se compte pas.
    crate::suivi_stock::exiger_suivi_sur(base, &article_id)?;
    crate::coeur::saisie::verifier_comptage(quantite_reelle)?;
    let dossier = base.dossier().to_string();
    let quantite_actuelle: f64 = base
        .lire_une(
            "SELECT COALESCE(quantite, 0) FROM stock_depot
             WHERE article_id = ?1 AND depot_id = ?2 AND dossier_id = ?3",
            &parametres![article_id.clone(), depot_id.clone(), dossier.clone()],
            |r| r.get::<f64>(0),
        )
        .ok()
        .flatten()
        .unwrap_or(0.0);
    let delta = quantite_reelle - quantite_actuelle;
    let now = maintenant_iso();
    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur = crate::argent::id_utilisateur_par_role_sur(base, role);
    base.executer(
        "INSERT INTO mouvement_stock
         (id, article_id, depot_id, type_mouvement, quantite_delta,
          motif, operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
         VALUES (?1,?2,?3,'ajustement',?4,CAST(?5 AS TEXT),?6,?7,?8,?8,?7,'app',?9)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), article_id, depot_id, delta, motif,
            uuid::Uuid::new_v4().to_string(), auteur, now, dossier
        ],
    )
    .map_err(|e| e.0)?;
    Ok(())
}

pub fn lire_fournisseur_detail_sur_base(base: &mut Base, fournisseur_id: String) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        "SELECT id, nom, telephone, adresse, nif, email, est_voisin, cree_le
         FROM fournisseur WHERE id = ?1 AND dossier_id = ?2",
        &parametres![fournisseur_id, dossier],
        |r| {
            Ok(serde_json::json!({
                "id":         r.get::<String>(0)?,
                "nom":        r.get::<String>(1)?,
                "telephone":  r.get::<Option<String>>(2)?,
                "adresse":    r.get::<Option<String>>(3)?,
                "nif":        r.get::<Option<String>>(4)?,
                "email":      r.get::<Option<String>>(5)?,
                "est_voisin": r.get::<i64>(6)? != 0,
                "cree_le":    r.get::<String>(7)?,
            }))
        },
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Fournisseur introuvable".to_string())
}

pub fn lire_fiche_fournisseur_sur_base(base: &mut Base, fournisseur_id: String) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let (nb_achats, derniere_cmd): (i64, Option<String>) = base
        .lire_une(
            "SELECT COUNT(*), MAX(date_mouvement)
             FROM mouvement_stock
             WHERE type_mouvement IN ('achat','entree','reception') AND quantite_delta > 0
               AND fournisseur_id = ?1 AND dossier_id = ?2",
            &parametres![fournisseur_id.clone(), dossier.clone()],
            |r| Ok((r.get::<i64>(0)?, r.get::<Option<String>>(1)?)),
        )
        .map_err(|e| e.0)?
        .unwrap_or((0, None));

    let (total_achats, total_paye): (i64, i64) = base
        .lire_une(
            &format!(
                "SELECT {DETTE_PIECES},
                        CAST(COALESCE((SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                                       WHERE pf.fournisseur_id = f.id AND NOT EXISTS (SELECT 1 FROM piece_commerciale pa WHERE pa.id = pf.piece_id AND pa.statut = 'annule')), 0) AS BIGINT)
                 FROM fournisseur f WHERE f.id = ?1 AND f.dossier_id = ?2"
            ),
            &parametres![fournisseur_id.clone(), dossier.clone()],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
        )
        .map_err(|e| e.0)?
        .unwrap_or((0, 0));
    let dette = (total_achats - total_paye).max(0);

    let paiements: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT pf.id, pf.montant, pf.mode, pf.note, pf.date_paiement, u.nom,
                    COALESCE(pc.numero, ''),
                    pf.annule_paiement_id IS NOT NULL,
                    EXISTS(SELECT 1 FROM paiement_fournisseur x WHERE x.annule_paiement_id = pf.id),
                    CAST(COALESCE((SELECT SUM(lp.montant_ht + lp.montant_tva)
                                   FROM ligne_piece lp WHERE lp.piece_id = pf.piece_id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(y.montant) FROM paiement_fournisseur y
                                   WHERE y.piece_id = pf.piece_id
                                     AND y.date_paiement <= pf.date_paiement), 0) AS BIGINT),
                    -- Ce qui etait deja rendu en avoir ce jour-la (D70).
                    CAST(COALESCE((SELECT SUM(la.montant_ht + la.montant_tva)
                                   FROM piece_commerciale av JOIN ligne_piece la ON la.piece_id = av.id
                                   WHERE av.piece_origine_id = pf.piece_id
                                     AND av.type_piece = 'avoir_fournisseur'
                                     AND av.statut NOT IN ('paye', 'annule', 'brouillon')
                                     AND av.date_piece <= pf.date_paiement), 0) AS BIGINT)
             FROM paiement_fournisseur pf
             LEFT JOIN utilisateur u ON u.id = pf.auteur_id
             LEFT JOIN piece_commerciale pc ON pc.id = pf.piece_id
             WHERE pf.fournisseur_id = ?1 AND pf.dossier_id = ?2
             ORDER BY pf.date_paiement DESC",
            &parametres![fournisseur_id.clone(), dossier.clone()],
            |r| {
                let total_faf: i64 = r.get::<i64>(9)?;
                let verse_cumule: i64 = r.get::<i64>(10)?;
                Ok(serde_json::json!({
                    "id":             r.get::<String>(0)?,
                    "montant":        r.get::<i64>(1)?,
                    "mode":           r.get::<String>(2)?,
                    "note":           r.get::<Option<String>>(3)?,
                    "date_paiement":  r.get::<String>(4)?,
                    "auteur_nom":     r.get::<Option<String>>(5)?,
                    "numero_facture": r.get::<String>(6)?,
                    "est_annulation": r.get::<bool>(7)?,
                    "annule":         r.get::<bool>(8)?,
                    "reste_apres":    crate::coeur::annulations::reste_a_payer(total_faf, verse_cumule, r.get::<i64>(11)?),
                }))
            },
        )
        .map_err(|e| e.0)?;

    let achats: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT ms.id, a.nom, ms.quantite_delta,
                    COALESCE(ms.prix_achat_unitaire, a.dernier_prix_achat, 0),
                    ms.date_mouvement, COALESCE(pc.id, ''), COALESCE(pc.numero, '')
             FROM mouvement_stock ms
             JOIN article a ON a.id = ms.article_id
             LEFT JOIN piece_commerciale pc ON ms.type_mouvement = 'achat' AND pc.id = ms.operation_id
             WHERE ms.type_mouvement IN ('achat','entree','reception') AND ms.quantite_delta > 0
               AND ms.fournisseur_id = ?1 AND ms.dossier_id = ?2
             ORDER BY ms.date_mouvement DESC LIMIT 50",
            &parametres![fournisseur_id, dossier],
            |r| {
                Ok(serde_json::json!({
                    "id":             r.get::<String>(0)?,
                    "article_nom":    r.get::<String>(1)?,
                    "quantite":       r.get::<f64>(2)?,
                    "prix_achat":     r.get::<i64>(3)?,
                    "date_mouvement": r.get::<String>(4)?,
                    "piece_id":       r.get::<String>(5)?,
                    "piece_numero":   r.get::<String>(6)?,
                }))
            },
        )
        .map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "stats": {
            "total_achats":      total_achats,
            "nb_achats":         nb_achats,
            "dette":             dette,
            "total_paye":        total_paye,
            "derniere_commande": derniere_cmd,
        },
        "paiements": paiements,
        "achats":    achats,
    }))
}

/// Symetrique de `creances::annuler_reglement` : contre-passation, et
/// l'argent RENTRE dans le tiroir si le fournisseur rembourse.
pub fn annuler_paiement_fournisseur_sur_base(
    base: &mut Base,
    paiement_id: String,
    motif: String,
    remboursement: bool,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    if motif.trim().is_empty() {
        return Err("Le motif est obligatoire : c'est lui qui explique \
                    la correction au fournisseur et au controle."
            .to_string());
    }
    let dossier = base.dossier().to_string();
    let role = utilisateur_role.as_deref().unwrap_or("patron");
    let auteur_id = crate::argent::id_utilisateur_par_role_sur(base, role);
    let maintenant = maintenant_iso();

    let (montant, mode, fournisseur_id, piece_id, saisi_le, est_annulation): (i64, String, String, Option<String>, String, bool) = base
        .lire_une(
            "SELECT montant, mode, fournisseur_id, piece_id, cree_le, annule_paiement_id IS NOT NULL
             FROM paiement_fournisseur WHERE id = ?1 AND dossier_id = ?2",
            &parametres![paiement_id.clone(), dossier.clone()],
            |r| Ok((r.get::<i64>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<Option<String>>(3)?, r.get::<String>(4)?, r.get::<bool>(5)?)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Paiement introuvable".to_string())?;
    if est_annulation {
        return Err("Cette ligne est déjà une annulation — on n'annule \
                    pas une annulation."
            .to_string());
    }
    let deja: i64 = base
        .lire_une(
            "SELECT COUNT(*) FROM paiement_fournisseur WHERE annule_paiement_id = ?1 AND dossier_id = ?2",
            &parametres![paiement_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    if deja > 0 {
        return Err("Ce paiement a déjà été annulé.".to_string());
    }
    let dans_session_ouverte = crate::caisses::saisi_dans_la_session_ouverte_sur(base, &saisi_le)?;
    // Un virement ou un cheque ne passe pas par le tiroir (D29).
    let touche_la_caisse = mode != "virement" && mode != "cheque";
    let effet = crate::coeur::calcul::effet_caisse_annulation(remboursement, dans_session_ouverte, touche_la_caisse);
    let contre_passer = effet == crate::coeur::calcul::EffetCaisse::ContrePassation;
    let session_id = if contre_passer { Some(crate::caisses::exiger_sur(base, None)?) } else { None };

    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "INSERT INTO paiement_fournisseur
         (id, fournisseur_id, piece_id, montant, mode, note,
          auteur_id, date_paiement, cree_le, origine, annule_paiement_id, dossier_id)
         VALUES (?1,?2,CAST(?3 AS TEXT),?4,?5,?6,?7,?8,?8,'annulation',?9,?10)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), fournisseur_id, piece_id.clone(), -montant, mode.clone(),
            format!("Annulation — {}", motif.trim()), auteur_id.clone(), maintenant.clone(),
            paiement_id.clone(), dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    // La FAF soldee redevient due.
    if let Some(ref pid) = piece_id {
        let (total, verse, avoirs) = crate::argent::chiffres_facture_fournisseur_sur(&mut tx, pid)?;
        if crate::coeur::annulations::reste_a_payer(total, verse, avoirs) > 0 {
            let _ = tx.executer(
                "UPDATE piece_commerciale SET statut = 'emis', modifie_le = ?1
                 WHERE id = ?2 AND statut = 'paye' AND dossier_id = ?3",
                &parametres![maintenant.clone(), pid.clone(), dossier.clone()],
            );
        }
    }

    if let Some(sid) = session_id {
        tx.executer(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif, libelle,
              operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1,?2,'entree',?3,?4,'remboursement',?5,?6,?7,?7,?8,'annulation',?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(), sid, mode, montant,
                format!("Annulation paiement fournisseur — {}", motif.trim()),
                paiement_id.clone(), maintenant.clone(), auteur_id.clone(), dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
    }
    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          ancien_valeur, nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'paiement_fournisseur_annule','paiement_fournisseur',?2,?3,?4,?5,'app',?6,?7)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), paiement_id, auteur_id,
            format!(r#"{{"montant":{}}}"#, montant),
            format!(
                r#"{{"motif":"{}","remboursement":{},"caisse":"{}"}}"#,
                motif.trim().replace('"', "'"), remboursement,
                if contre_passer { "entree" } else { "aucune" }
            ),
            maintenant, dossier
        ],
    );
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "montant_annule": montant, "entree_de_caisse": contre_passer }))
}
