//! Les journaux comptables, fabriques a la lecture (v3, E-3 — D23).
//!
//! Quatre journaux, du dossier courant, sur une periode :
//! - VT ventes : chaque vente au debit du client (TTC), au credit des
//!   ventes (HT) et de la TVA collectee ; une creance irrecouvrable ; la
//!   TVA d'un article rendu, au debit de la TVA et au credit des retours,
//!   le jour du retour (D53, D74) ;
//! - AC achats : chaque achat de marchandises (les entrees `achat` du
//!   stock, comme le cahier du jour) au credit du fournisseur ; ce qu'on
//!   lui rend, a son debit (D74) ;
//! - RG reglements : ce que les clients paient (tresorerie du mode de
//!   paiement / client ; un avoir utilise solde le client sur les
//!   ventes), ce qu'on paie aux fournisseurs et ce qu'ils nous
//!   remboursent (D74), et l'argent des retours
//!   (D71) : la dette eteinte solde le client sur les retours, sans
//!   tresorerie ; l'argent rendu sort de la tresorerie ; le complement
//!   d'un echange y entre, sur les ventes ;
//! - CA caisse : les depenses par categorie, les ecarts de cloture ;
//! - PA paie (Gescom Equipe, G-4) : chaque fiche validee (salaires bruts
//!   au debit, remunerations dues, cotisations, retenues, avances
//!   retenues au credit ; charges patronales), la fiche remplacee par
//!   une rectificative contre-passee le jour de celle-ci, les
//!   versements, les avances donnees et annulees. Lu seulement par qui
//!   prepare ou valide la paie : il nomme ce que chacun gagne.
//!
//! Les comptes viennent de l'affectation du dossier (E-2). Rien ne
//! s'ecrit. Un avoir garde par le client ne s'ecrit que le jour ou il
//! s'utilise ou se rembourse : une seule fois ; sa TVA, elle, sort le jour
//! du retour, comme au rapport TVA. Pas encore : l'avoir ne d'une facture
//! annulee puis UTILISE (il va encore aux retours), les OD, la TVA sur
//! achats (non saisie).

use std::collections::HashMap;

use crate::base::Base;
use crate::coeur::affectations::{cle_depense, cle_tresorerie};
use crate::coeur::journaux::{self as regles, credit, debit, equilibrer, simple, Ecriture};
use crate::parametres;

struct Periode {
    du: String,
    au: String,
}

fn periode(du: &str, au: &str) -> Result<Periode, String> {
    let du = crate::coeur::historique::jour_filtre(Some(du))?.ok_or("La période n'a pas de début.")?;
    let au = crate::coeur::historique::jour_filtre(Some(au))?.ok_or("La période n'a pas de fin.")?;
    if au < du {
        return Err("La fin de la période précède son début.".to_string());
    }
    Ok(Periode { du, au })
}

fn piece_courte(prefixe: &str, id: &str) -> String {
    format!("{prefixe}-{}", id.chars().take(8).collect::<String>().to_uppercase())
}

fn ventes(base: &mut Base, p: &Periode, a: &HashMap<String, String>) -> Result<Vec<Ecriture>, String> {
    let dossier = base.dossier().to_string();
    let lignes = base
        .lire_plusieurs(
            "SELECT v.id, v.date_vente, c.nom, p.numero,
                    CAST(SUM(CAST(lv.prix_pratique * lv.quantite AS BIGINT)) AS BIGINT),
                    CAST(SUM(COALESCE(lv.montant_tva, 0)) AS BIGINT)
             FROM vente v
             JOIN ligne_vente lv ON lv.vente_id = v.id
             JOIN client c ON c.id = v.client_id
             LEFT JOIN piece_commerciale p ON p.id = v.piece_id
             WHERE v.dossier_id = ?1 AND v.statut != 'annulee'
               AND SUBSTR(v.date_vente, 1, 10) >= ?2 AND SUBSTR(v.date_vente, 1, 10) <= ?3
             GROUP BY v.id, v.date_vente, c.nom, p.numero
             ORDER BY v.date_vente",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<Option<String>>(3)?,
                    r.get::<i64>(4)?,
                    r.get::<i64>(5)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    let mut v = Vec::new();
    for (id, date, client, numero, ttc, tva) in lignes {
        if ttc == 0 {
            continue;
        }
        v.push(equilibrer(Ecriture {
            journal: "VT",
            date: date.chars().take(10).collect(),
            piece: numero.unwrap_or_else(|| piece_courte("V", &id)),
            libelle: format!("Vente — {client}"),
            lignes: vec![
                debit(&a["ventes:clients"], ttc),
                credit(&a["ventes:marchandises"], ttc - tva),
                credit(&a["ventes:tva"], tva),
            ],
        })?);
    }

    // Les creances passees en perte : ce qui restait du, a la date du geste.
    let pertes = base
        .lire_plusieurs(
            "SELECT ci.vente_id, ci.date_marque, c.nom,
                    CAST(COALESCE((SELECT SUM(CAST(lv.prix_pratique * lv.quantite AS BIGINT))
                       FROM ligne_vente lv WHERE lv.vente_id = v.id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(pa.montant) FROM paiement pa
                       WHERE pa.vente_id = v.id AND pa.dossier_id = ?1), 0) AS BIGINT)
             FROM creance_irrecouvrable ci
             JOIN vente v ON v.id = ci.vente_id
             JOIN client c ON c.id = v.client_id
             WHERE ci.dossier_id = ?1 AND v.statut != 'annulee'
               AND SUBSTR(ci.date_marque, 1, 10) >= ?2 AND SUBSTR(ci.date_marque, 1, 10) <= ?3
             ORDER BY ci.date_marque",
            &parametres![dossier, p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<i64>(3)?, r.get::<i64>(4)?)),
        )
        .map_err(|e| e.0)?;
    for (id, date, client, total, paye) in pertes {
        if let Some(e) = simple(
            "VT",
            &date,
            piece_courte("IRR", &id),
            format!("Créance irrécouvrable — {client}"),
            &a["ventes:irrecouvrables"],
            &a["ventes:clients"],
            total - paye,
        ) {
            v.push(e);
        }
    }

    // La TVA des articles rendus : les reglements passent le retour TTC,
    // cette ecriture en sort la TVA. Meme source que le rapport TVA (D53).
    let retours = crate::rapports::retours_taxes_sur(base, &p.au, None, |d| {
        let jour: String = d.chars().take(10).collect();
        crate::rapports::entre(&jour, &p.du, &p.au)
    })?;
    let taxes: Vec<_> = retours.iter().map(|r| r.taxe.clone()).collect();
    for (r, tva) in retours.iter().zip(crate::coeur::tva::tva_de_chaque_retour(&taxes)) {
        if r.taxe.dans_periode && r.taxe.deduit {
            v.extend(simple(
                "VT",
                &r.date,
                piece_courte("R", &r.id),
                format!("TVA d'un article rendu — {}", r.client),
                &a["ventes:tva"],
                &a["ventes:retours"],
                tva,
            ));
        }
    }
    v.sort_by(|x, y| x.date.cmp(&y.date));
    Ok(v)
}

/// Une operation de marchandise avec un fournisseur, ses lignes regroupees.
struct Marchandise {
    op: String,
    date: String,
    fournisseur: String,
    /// La piece qui la porte (un avoir fournisseur : AVF).
    numero: Option<String>,
    /// Negatif : la marchandise repart.
    montant: i64,
}

/// Les entrees `achat` ou les sorties `retour_fournisseur` du stock, dans
/// l'ordre. Une marchandise rendue sans facture n'a pas de prix : elle n'a
/// jamais ete un achat, elle ne s'ecrit pas.
fn marchandises(base: &mut Base, p: &Periode, type_mouvement: &str) -> Result<Vec<Marchandise>, String> {
    let dossier = base.dossier().to_string();
    let lignes = base
        .lire_plusieurs(
            "SELECT COALESCE(ms.operation_id, ms.id), ms.date_mouvement, COALESCE(f.nom, 'Sans fournisseur'),
                    ms.quantite_delta, COALESCE(ms.prix_achat_unitaire, a.dernier_prix_achat, 0), pc.numero
             FROM mouvement_stock ms
             JOIN article a ON a.id = ms.article_id
             LEFT JOIN fournisseur f ON f.id = ms.fournisseur_id
             LEFT JOIN piece_commerciale pc ON pc.id = ms.operation_id AND pc.dossier_id = ?1
             WHERE ms.type_mouvement = ?4 AND ms.dossier_id = ?1
               AND (ms.type_mouvement = 'achat' OR ms.prix_achat_unitaire IS NOT NULL)
               AND SUBSTR(ms.date_mouvement, 1, 10) >= ?2 AND SUBSTR(ms.date_mouvement, 1, 10) <= ?3
             ORDER BY ms.date_mouvement",
            &parametres![dossier, p.du.clone(), p.au.clone(), type_mouvement],
            |r| {
                // Meme arrondi que le cahier du jour, ligne par ligne.
                Ok(Marchandise {
                    op: r.get::<String>(0)?,
                    date: r.get::<String>(1)?,
                    fournisseur: r.get::<String>(2)?,
                    montant: (r.get::<i64>(4)? as f64 * r.get::<f64>(3)?).round() as i64,
                    numero: r.get::<Option<String>>(5)?,
                })
            },
        )
        .map_err(|e| e.0)?;
    Ok(par_operation(lignes))
}

/// Les factures d'une marchandise entree par un bon de reception : le bon
/// n'a pas de prix et la facture ne refait pas entrer le stock, aucun
/// mouvement `achat` ne les porte. Leurs lignes se valorisent comme un
/// achat, et comme le retour qui les annule. Une facture `annule` sans
/// avoir n'a jamais ete validee.
fn achats_recus_par_un_bon(base: &mut Base, p: &Periode) -> Result<Vec<Marchandise>, String> {
    let dossier = base.dossier().to_string();
    let lignes = base
        .lire_plusieurs(
            "SELECT fa.id, fa.date_piece, COALESCE(f.nom, 'Sans fournisseur'),
                    lp.quantite, lp.prix_unitaire, COALESCE(uv.facteur, 1.0)
             FROM piece_commerciale fa
             JOIN piece_commerciale br ON br.id = fa.piece_origine_id AND br.dossier_id = ?1
                  AND br.type_piece = 'bon_reception'
             JOIN ligne_piece lp ON lp.piece_id = fa.id AND lp.dossier_id = ?1
             LEFT JOIN unite_vente uv ON uv.id = lp.unite_vente_id
             LEFT JOIN fournisseur f ON f.id = fa.tiers_id
             WHERE fa.type_piece = 'facture_fournisseur' AND fa.dossier_id = ?1 AND fa.origine <> 'achat'
               AND fa.statut <> 'brouillon'
               AND (fa.statut <> 'annule'
                    OR EXISTS (SELECT 1 FROM piece_commerciale av
                               WHERE av.piece_origine_id = fa.id AND av.dossier_id = ?1
                                 AND av.type_piece = 'avoir_fournisseur'))
               AND NOT EXISTS (SELECT 1 FROM mouvement_stock ms
                               WHERE ms.operation_id = fa.id AND ms.dossier_id = ?1 AND ms.type_mouvement = 'achat')
               AND SUBSTR(fa.date_piece, 1, 10) >= ?2 AND SUBSTR(fa.date_piece, 1, 10) <= ?3
             ORDER BY fa.date_piece",
            &parametres![dossier, p.du.clone(), p.au.clone()],
            |r| {
                let (quantite, facteur) = (r.get::<f64>(3)?, r.get::<f64>(5)?);
                let prix = crate::coeur::calcul::prix_en_unite_de_base(r.get::<i64>(4)?, facteur);
                Ok(Marchandise {
                    op: r.get::<String>(0)?,
                    date: r.get::<String>(1)?,
                    fournisseur: r.get::<String>(2)?,
                    montant: (prix as f64 * quantite * facteur).round() as i64,
                    numero: None,
                })
            },
        )
        .map_err(|e| e.0)?;
    Ok(par_operation(lignes))
}

/// Les lignes d'une meme operation font une seule ecriture.
fn par_operation(lignes: Vec<Marchandise>) -> Vec<Marchandise> {
    let mut rang: HashMap<String, usize> = HashMap::new();
    let mut v: Vec<Marchandise> = Vec::new();
    for l in lignes {
        match rang.get(&l.op) {
            Some(&i) => v[i].montant += l.montant,
            None => {
                rang.insert(l.op.clone(), v.len());
                v.push(l);
            }
        }
    }
    v
}

fn achats(base: &mut Base, p: &Periode, a: &HashMap<String, String>) -> Result<Vec<Ecriture>, String> {
    let fournisseurs = &a["achats:fournisseurs"];
    let mut v = Vec::new();
    let mut achetees = marchandises(base, p, "achat")?;
    achetees.extend(achats_recus_par_un_bon(base, p)?);
    for m in achetees {
        v.extend(simple(
            "AC",
            &m.date,
            piece_courte("A", &m.op),
            format!("Achat — {}", m.fournisseur),
            &a["achats:marchandises"],
            fournisseurs,
            m.montant,
        ));
    }
    for m in marchandises(base, p, crate::coeur::stock::RETOUR_FOURNISSEUR)? {
        v.extend(simple(
            "AC",
            &m.date,
            m.numero.unwrap_or_else(|| piece_courte("A", &m.op)),
            format!("Rendu au fournisseur — {}", m.fournisseur),
            &a["achats:retours"],
            fournisseurs,
            m.montant,
        ));
    }
    v.sort_by(|x, y| x.date.cmp(&y.date));
    Ok(v)
}

fn reglements(base: &mut Base, p: &Periode, a: &HashMap<String, String>) -> Result<Vec<Ecriture>, String> {
    let dossier = base.dossier().to_string();
    // Une vente annulee a quitte VT : la dette qu'un retour y avait eteinte
    // n'a plus rien en face, elle ne se lit pas. De meme la valeur qu'un
    // echange a portee d'une vente annulee sur la nouvelle (D75) : le
    // client l'avait payee, elle le solde deja. Et quand la facture nee de
    // l'echange s'annule, la valeur qui retourne (ou qui etait retournee)
    // sur la premiere vente ne rend aucune marchandise vendue.
    let clients = base
        .lire_plusieurs(
            "SELECT pa.id, pa.date_paiement, pa.montant, pa.mode, c.nom, COALESCE(pa.origine, '')
             FROM paiement pa
             JOIN vente v ON v.id = pa.vente_id
             JOIN client c ON c.id = v.client_id
             WHERE pa.dossier_id = ?1
               AND NOT (pa.mode = 'retour' AND (v.statut = 'annulee' OR pa.origine = ?4 OR EXISTS (
                     SELECT 1 FROM avoir a JOIN vente prise ON prise.id = a.vente_utilisation_id
                     WHERE a.origine IN (?6, ?7) AND a.cree_le = pa.date_paiement
                       AND a.dossier_id = ?1 AND prise.statut = 'annulee')))
               AND NOT (pa.origine = ?4 AND EXISTS (
                     SELECT 1 FROM avoir a
                     JOIN retour rt ON rt.id = a.retour_id
                     JOIN vente avant ON avant.id = rt.vente_id
                     WHERE a.vente_utilisation_id = pa.vente_id AND a.origine IN (?4, ?5)
                       AND a.dossier_id = ?1 AND avant.statut = 'annulee'))
               AND SUBSTR(pa.date_paiement, 1, 10) >= ?2 AND SUBSTR(pa.date_paiement, 1, 10) <= ?3
             ORDER BY pa.date_paiement",
            &parametres![
                dossier.clone(), p.du.clone(), p.au.clone(),
                crate::coeur::calcul::REPORT_ARGENT, crate::coeur::calcul::REPORT_AVOIR,
                crate::coeur::calcul::REPRIS_ARGENT, crate::coeur::calcul::REPRIS_AVOIR
            ],
            |r| {
                Ok((
                    r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?,
                    r.get::<String>(4)?, r.get::<String>(5)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    let mut v = Vec::new();
    for (id, date, montant, mode, client, origine) in clients {
        let (compte, libelle) = if origine == crate::coeur::calcul::REPORT_ARGENT {
            (a["ventes:retours"].clone(), format!("Article rendu en échange — {client}"))
        } else if mode == "avoir" {
            (a["ventes:retours"].clone(), format!("Avoir utilisé — {client}"))
        } else if mode == crate::coeur::calcul::MODE_ETEINT_PAR_RETOUR {
            // Aucun argent n'est entre : le client doit moins, parce que
            // la marchandise est revenue.
            (a["ventes:retours"].clone(), format!("Retour déduit de la dette — {client}"))
        } else {
            (a[cle_tresorerie(&mode)].clone(), format!("Règlement {} — {client}", regles::libelle_mode(&mode)))
        };
        if let Some(e) = simple("RG", &date, piece_courte("P", &id), libelle, &compte, &a["ventes:clients"], montant) {
            v.push(e);
        }
    }
    v.extend(argent_des_retours(base, p, a)?);
    let fournisseurs = base
        .lire_plusieurs(
            "SELECT pf.id, pf.date_paiement, pf.montant, pf.mode, COALESCE(f.nom, 'Fournisseur')
             FROM paiement_fournisseur pf
             LEFT JOIN fournisseur f ON f.id = pf.fournisseur_id
             WHERE pf.dossier_id = ?1
               AND SUBSTR(pf.date_paiement, 1, 10) >= ?2 AND SUBSTR(pf.date_paiement, 1, 10) <= ?3
             ORDER BY pf.date_paiement",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?, r.get::<String>(4)?)),
        )
        .map_err(|e| e.0)?;
    for (id, date, montant, mode, fournisseur) in fournisseurs {
        if let Some(e) = simple(
            "RG",
            &date,
            piece_courte("PF", &id),
            format!("Paiement {} — {fournisseur}", regles::libelle_mode(&mode)),
            &a["achats:fournisseurs"],
            &a[cle_tresorerie(&mode)],
            montant,
        ) {
            v.push(e);
        }
    }
    // Ce que le fournisseur rembourse d'une marchandise rendue : l'argent
    // entre, et il ne nous le doit plus (AC l'a mis a son debit). Le
    // mouvement ne porte pas l'avoir ; ils ont le meme instant.
    let rembourses = base
        .lire_plusieurs(
            "SELECT mc.id, mc.date_mouvement, mc.montant, mc.moyen,
                    COALESCE((SELECT MIN(f.nom) FROM piece_commerciale pc
                              JOIN fournisseur f ON f.id = pc.tiers_id
                              WHERE pc.type_piece = 'avoir_fournisseur' AND pc.dossier_id = ?1
                                AND pc.date_piece = mc.date_mouvement), 'Fournisseur')
             FROM mouvement_caisse mc
             WHERE mc.motif = 'retour_fournisseur' AND mc.sens = 'entree' AND mc.dossier_id = ?1
               AND SUBSTR(mc.date_mouvement, 1, 10) >= ?2 AND SUBSTR(mc.date_mouvement, 1, 10) <= ?3
             ORDER BY mc.date_mouvement",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?, r.get::<String>(4)?)),
        )
        .map_err(|e| e.0)?;
    for (id, date, montant, moyen, fournisseur) in rembourses {
        v.extend(simple(
            "RG",
            &date,
            piece_courte("PF", &id),
            format!("Remboursé par le fournisseur {} — {fournisseur}", regles::libelle_mode(&moyen)),
            &a[cle_tresorerie(&moyen)],
            &a["achats:fournisseurs"],
            montant,
        ));
    }
    // Avant le 25/09, un achat comptant SANS fournisseur sortait de la
    // caisse sans `paiement_fournisseur` : AC le passait au 401 et rien
    // ne le soldait — une dette envers personne. Sa sortie de caisse le
    // solde ici. Depuis, ces achats vont au « Fournisseur divers » et
    // passent par le paiement ci-dessus : la requete ne les voit plus.
    let anciens = base
        .lire_plusieurs(
            "SELECT mc.id, mc.date_mouvement, mc.montant, mc.moyen
             FROM mouvement_caisse mc
             WHERE mc.motif = 'achat' AND mc.sens = 'sortie' AND mc.dossier_id = ?1
               AND SUBSTR(mc.date_mouvement, 1, 10) >= ?2 AND SUBSTR(mc.date_mouvement, 1, 10) <= ?3
               AND EXISTS (SELECT 1 FROM mouvement_stock ms
                           WHERE ms.operation_id = mc.operation_id AND ms.type_mouvement = 'achat'
                             AND ms.fournisseur_id IS NULL AND ms.dossier_id = ?1)
             ORDER BY mc.date_mouvement",
            &parametres![dossier, p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?)),
        )
        .map_err(|e| e.0)?;
    for (id, date, montant, moyen) in anciens {
        if let Some(e) = simple(
            "RG",
            &date,
            piece_courte("PF", &id),
            format!("Paiement {} — Sans fournisseur", regles::libelle_mode(&moyen)),
            &a["achats:fournisseurs"],
            &a[cle_tresorerie(&moyen)],
            montant,
        ) {
            v.push(e);
        }
    }
    v.sort_by(|x, y| x.date.cmp(&y.date));
    Ok(v)
}

/// L'argent qu'un retour a fait bouger, lu dans le livre de caisse : rendu
/// au client (retour, reliquat d'echange, avoir rembourse) ou paye par lui
/// (complement d'echange).
///
/// Le mouvement porte le retour, ou la piece AVC. Sur une vente ANNULEE
/// (l'AVC d'annulation, ou un retour fait avant elle), il solde le client
/// et pas les ventes : la vente a quitte VT, ses reglements sont restes en
/// RG. Un avoir accorde sans marchandise a son propre compte. L'annulation
/// d'un reglement porte la vente : son paiement negatif est deja dans RG,
/// on ne la lit pas ici.
fn argent_des_retours(base: &mut Base, p: &Periode, a: &HashMap<String, String>) -> Result<Vec<Ecriture>, String> {
    let dossier = base.dossier().to_string();
    let lignes = base
        .lire_plusieurs(
            "SELECT mc.id, mc.date_mouvement, mc.montant, mc.moyen, mc.motif,
                    COALESCE(cr.nom, cp.nom, 'Client'),
                    CASE WHEN v.statut = 'annulee' THEN 'annulation' ELSE COALESCE(pc.origine, '') END
             FROM mouvement_caisse mc
             LEFT JOIN retour rt ON rt.id = mc.operation_id AND rt.dossier_id = ?1
             LEFT JOIN vente v ON v.id = rt.vente_id AND v.dossier_id = ?1
             LEFT JOIN client cr ON cr.id = v.client_id
             LEFT JOIN piece_commerciale pc ON pc.id = mc.operation_id AND pc.dossier_id = ?1
                  AND pc.type_piece = 'avoir_client'
             LEFT JOIN client cp ON cp.id = pc.tiers_id
             WHERE mc.dossier_id = ?1
               AND mc.motif IN ('remboursement', 'remboursement_reliquat', 'complement_echange')
               AND (rt.id IS NOT NULL OR pc.id IS NOT NULL)
               AND SUBSTR(mc.date_mouvement, 1, 10) >= ?2 AND SUBSTR(mc.date_mouvement, 1, 10) <= ?3
             ORDER BY mc.date_mouvement",
            &parametres![dossier, p.du.clone(), p.au.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<i64>(2)?,
                    r.get::<String>(3)?,
                    r.get::<String>(4)?,
                    r.get::<String>(5)?,
                    r.get::<String>(6)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    let mut v = Vec::new();
    for (id, date, montant, moyen, motif, client, origine) in lignes {
        let tresorerie = &a[cle_tresorerie(&moyen)];
        let mode = regles::libelle_mode(&moyen);
        let piece = piece_courte("R", &id);
        let annulee = origine == "annulation";
        v.extend(if motif == "complement_echange" {
            let compte = if annulee { "ventes:clients" } else { "ventes:marchandises" };
            simple("RG", &date, piece, format!("Complément d'échange {mode} — {client}"), tresorerie, &a[compte], montant)
        } else {
            let compte = match origine.as_str() {
                "annulation" => "ventes:clients",
                "geste" => "ventes:avoirs",
                _ => "ventes:retours",
            };
            simple("RG", &date, piece, format!("Remboursé au client {mode} — {client}"), &a[compte], tresorerie, montant)
        });
    }
    Ok(v)
}

fn caisse(base: &mut Base, p: &Periode, a: &HashMap<String, String>) -> Result<Vec<Ecriture>, String> {
    let dossier = base.dossier().to_string();
    let depenses = base
        .lire_plusieurs(
            "SELECT id, date_mouvement, montant, moyen, categorie, COALESCE(libelle, '')
             FROM mouvement_caisse
             WHERE motif = 'depense' AND dossier_id = ?1
               AND SUBSTR(date_mouvement, 1, 10) >= ?2 AND SUBSTR(date_mouvement, 1, 10) <= ?3
             ORDER BY date_mouvement",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<i64>(2)?,
                    r.get::<String>(3)?,
                    r.get::<Option<String>>(4)?,
                    r.get::<String>(5)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    let mut v = Vec::new();
    for (id, date, montant, moyen, categorie, libelle) in depenses {
        let texte = if libelle.is_empty() { "Dépense".to_string() } else { format!("Dépense — {libelle}") };
        if let Some(e) = simple(
            "CA",
            &date,
            piece_courte("D", &id),
            texte,
            &a[cle_depense(categorie.as_deref())],
            &a[cle_tresorerie(&moyen)],
            montant,
        ) {
            v.push(e);
        }
    }
    let ecarts = base
        .lire_plusieurs(
            "SELECT id, ferme_le, ecart FROM session_caisse
             WHERE statut = 'fermee' AND ecart <> 0 AND dossier_id = ?1
               AND SUBSTR(ferme_le, 1, 10) >= ?2 AND SUBSTR(ferme_le, 1, 10) <= ?3
             ORDER BY ferme_le",
            &parametres![dossier, p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?)),
        )
        .map_err(|e| e.0)?;
    let especes = &a["tresorerie:especes"];
    for (id, date, ecart) in ecarts {
        // ecart = compte - theorique (coeur::caisse) : negatif, il manque.
        let e = if ecart < 0 {
            simple("CA", &date, piece_courte("S", &id), "Manquant à la clôture".into(), &a["caisse:ecart_manquant"], especes, -ecart)
        } else {
            simple("CA", &date, piece_courte("S", &id), "Excédent à la clôture".into(), especes, &a["caisse:ecart_excedent"], ecart)
        };
        v.extend(e);
    }
    v.sort_by(|x, y| x.date.cmp(&y.date));
    Ok(v)
}

/// L'ecriture d'une fiche validee, depuis ses lignes. `sens` -1 : la
/// contre-passation d'une fiche remplacee.
fn ecriture_fiche(
    date: &str,
    piece: String,
    libelle: String,
    lignes: &[crate::coeur::paie::Ligne],
    a: &HashMap<String, String>,
    sens: i64,
) -> Result<Option<Ecriture>, String> {
    use crate::coeur::paie as p;
    let organisme = |l: &p::Ligne| l.source.clone().unwrap_or_else(|| a["paie:organismes"].clone());
    let brut: i64 = lignes.iter().filter(|l| l.genre != p::CHARGE && l.montant > 0).map(|l| l.montant).sum();
    let cot: i64 = lignes.iter().filter(|l| l.genre == p::COTISATION).map(|l| -l.montant).sum();
    let ret: i64 = lignes.iter().filter(|l| l.genre == p::RETENUE).map(|l| -l.montant).sum();
    let av: i64 = lignes.iter().filter(|l| l.genre == p::AVANCE).map(|l| -l.montant).sum();
    // D56 : la commission reprise annule une charge deja passee, elle
    // n'est pas un produit — au credit des salaires, en moins du du.
    let rep: i64 = lignes.iter().filter(|l| l.genre == p::REPRISE).map(|l| -l.montant).sum();
    let dues = &a["paie:remunerations_dues"];
    let mut l = vec![
        debit(&a["paie:salaires"], brut),
        credit(dues, brut - cot - ret - rep),
        credit(&a["paie:retenues"], ret),
        credit(&a["paie:salaires"], rep),
    ];
    for x in lignes.iter().filter(|l| l.genre == p::COTISATION) {
        l.push(credit(&organisme(x), -x.montant));
    }
    for x in lignes.iter().filter(|l| l.genre == p::CHARGE) {
        l.push(debit(&a["paie:charges_sociales"], x.montant));
        l.push(credit(&organisme(x), x.montant));
    }
    l.push(debit(dues, av));
    l.push(credit(&a["paie:avances"], av));
    if sens < 0 {
        for x in &mut l {
            std::mem::swap(&mut x.debit, &mut x.credit);
        }
    }
    let e = equilibrer(Ecriture { journal: "PA", date: date.chars().take(10).collect(), piece, libelle, lignes: l })?;
    Ok(if e.lignes.is_empty() { None } else { Some(e) })
}

fn paie(base: &mut Base, p: &Periode, a: &HashMap<String, String>) -> Result<Vec<Ecriture>, String> {
    let dossier = base.dossier().to_string();
    let mut v = Vec::new();
    // Les fiches validees dans la periode, et celles remplacees par une
    // rectificative validee dans la periode (contre-passees ce jour-la).
    let fiches = base
        .lire_plusieurs(
            "SELECT f.id, f.numero, f.nom, f.valide_le, 1 FROM fiche_paie f
             WHERE f.dossier_id = ?1 AND f.statut IN ('validee', 'remplacee')
               AND SUBSTR(f.valide_le, 1, 10) >= ?2 AND SUBSTR(f.valide_le, 1, 10) <= ?3
             UNION ALL
             SELECT f.id, f.numero, f.nom, n.valide_le, -1 FROM fiche_paie f
             JOIN fiche_paie n ON n.rectifie_id = f.id AND n.dossier_id = f.dossier_id AND n.statut IN ('validee', 'remplacee')
             WHERE f.dossier_id = ?1 AND f.statut = 'remplacee'
               AND SUBSTR(n.valide_le, 1, 10) >= ?2 AND SUBSTR(n.valide_le, 1, 10) <= ?3",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<String>(3)?, r.get::<i64>(4)?)),
        )
        .map_err(|e| e.0)?;
    for (id, numero, nom, date, sens) in fiches {
        let lignes = base
            .lire_plusieurs(
                "SELECT genre, libelle, montant, source FROM ligne_paie WHERE fiche_id = ?1 AND dossier_id = ?2 ORDER BY rang",
                &parametres![id, dossier.clone()],
                |r| {
                    Ok(crate::coeur::paie::Ligne {
                        genre: r.get(0)?,
                        libelle: r.get(1)?,
                        quantite: None,
                        prix: None,
                        montant: r.get(2)?,
                        source: r.get(3)?,
                        saisie: false,
                    })
                },
            )
            .map_err(|e| e.0)?;
        let libelle = if sens > 0 { format!("Paie — {nom}") } else { format!("Paie remplacée par sa rectificative — {nom}") };
        v.extend(ecriture_fiche(&date, numero, libelle, &lignes, a, sens)?);
    }
    let versements = base
        .lire_plusieurs(
            "SELECT v.date_versement, v.montant, v.moyen, f.numero, f.nom FROM versement_paie v
             JOIN fiche_paie f ON f.id = v.fiche_id AND f.dossier_id = v.dossier_id
             WHERE v.dossier_id = ?1 AND SUBSTR(v.date_versement, 1, 10) >= ?2 AND SUBSTR(v.date_versement, 1, 10) <= ?3",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?, r.get::<String>(2)?, r.get::<Option<String>>(3)?, r.get::<String>(4)?)),
        )
        .map_err(|e| e.0)?;
    for (date, montant, moyen, numero, nom) in versements {
        v.extend(simple(
            "PA",
            &date,
            numero.unwrap_or_default(),
            format!("Salaire versé {} — {nom}", regles::libelle_mode(&moyen)),
            &a["paie:remunerations_dues"],
            &a[cle_tresorerie(&moyen)],
            montant,
        ));
    }
    let avances = base
        .lire_plusieurs(
            "SELECT a.id, a.date_avance, a.montant, a.moyen, e.nom, a.nature FROM avance a
             JOIN employe e ON e.id = a.employe_id AND e.dossier_id = a.dossier_id
             WHERE a.dossier_id = ?1 AND SUBSTR(a.date_avance, 1, 10) >= ?2 AND SUBSTR(a.date_avance, 1, 10) <= ?3",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?, r.get::<String>(4)?, r.get::<String>(5)?)),
        )
        .map_err(|e| e.0)?;
    for (id, date, montant, moyen, nom, nature) in avances {
        // D47 : un pret s'ecrit comme une avance (421 / tresorerie), son
        // libelle le dit.
        let quoi = if nature == crate::coeur::pret::NATURE { "Prêt" } else { "Avance" };
        // Un trop-verse repris en avance (revue du 28/10, point 6) :
        // l'argent est sorti avec les versements, rien ne sort de la
        // tresorerie — la dette passe des remunerations dues (422, en
        // debit apres la rectificative) aux avances (421).
        let (contrepartie, libelle) = if moyen == crate::coeur::paie::MOYEN_TROP_VERSE {
            (&a["paie:remunerations_dues"], format!("Versé en trop, repris en avance — {nom}"))
        } else {
            (&a[cle_tresorerie(&moyen)], format!("{quoi} {} — {nom}", regles::libelle_mode(&moyen)))
        };
        v.extend(simple("PA", &date, piece_courte("AV", &id), libelle, &a["paie:avances"], contrepartie, montant));
    }
    // Une avance annulee : l'ecriture inverse, le jour de l'annulation.
    let annulees = base
        .lire_plusieurs(
            "SELECT a.id, a.annule_le, a.montant, a.moyen, e.nom, a.nature FROM avance a
             JOIN employe e ON e.id = a.employe_id AND e.dossier_id = a.dossier_id
             WHERE a.dossier_id = ?1 AND a.statut = 'annulee' AND a.annule_le IS NOT NULL
               AND SUBSTR(a.annule_le, 1, 10) >= ?2 AND SUBSTR(a.annule_le, 1, 10) <= ?3",
            &parametres![dossier.clone(), p.du.clone(), p.au.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?, r.get::<String>(3)?, r.get::<String>(4)?, r.get::<String>(5)?)),
        )
        .map_err(|e| e.0)?;
    for (id, date, montant, moyen, nom, nature) in annulees {
        let quoi = if nature == crate::coeur::pret::NATURE { "Prêt annulé" } else { "Avance annulée" };
        let contrepartie = if moyen == crate::coeur::paie::MOYEN_TROP_VERSE {
            &a["paie:remunerations_dues"]
        } else {
            &a[cle_tresorerie(&moyen)]
        };
        v.extend(simple("PA", &date, piece_courte("AV", &id), format!("{quoi} — {nom}"), contrepartie, &a["paie:avances"], montant));
    }
    // D47 : un pret rembourse hors paie (tresorerie / 421), ou son reste
    // remis (charge / 421).
    let reglements = base
        .lire_plusieurs(
            "SELECT r.id, r.date_reglement, r.genre, r.montant, r.moyen, e.nom FROM pret_reglement r
             JOIN avance a ON a.id = r.pret_id AND a.dossier_id = r.dossier_id
             JOIN employe e ON e.id = a.employe_id AND e.dossier_id = a.dossier_id
             WHERE r.dossier_id = ?1 AND SUBSTR(r.date_reglement, 1, 10) >= ?2 AND SUBSTR(r.date_reglement, 1, 10) <= ?3",
            &parametres![dossier, p.du.clone(), p.au.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<i64>(3)?,
                    r.get::<Option<String>>(4)?,
                    r.get::<String>(5)?,
                ))
            },
        )
        .map_err(|e| e.0)?;
    for (id, date, genre, montant, moyen, nom) in reglements {
        let (debit, libelle) = if genre == crate::coeur::pret::REMISE {
            (&a["paie:prets_remis"], format!("Prêt remis — {nom}"))
        } else {
            let moyen = moyen.unwrap_or_default();
            (&a[cle_tresorerie(&moyen)], format!("Prêt remboursé {} — {nom}", regles::libelle_mode(&moyen)))
        };
        v.extend(simple("PA", &date, piece_courte("PR", &id), libelle, debit, &a["paie:avances"], montant));
    }
    v.sort_by(|x, y| x.date.cmp(&y.date));
    Ok(v)
}

/// Les ecritures d'un journal (`VT`, `AC`, `RG`, `CA`, `PA`) ou de
/// tous. `avec_paie` : faux pour qui ne lit pas la paie (le serveur le
/// neutralise, `coeur::lecture`) — PA n'est alors ni fabrique ni rendu.
pub fn ecritures_sur(base: &mut Base, du: &str, au: &str, journal: Option<&str>, avec_paie: bool) -> Result<Vec<Ecriture>, String> {
    let p = periode(du, au)?;
    if let Some(j) = journal {
        if !regles::JOURNAUX.iter().any(|(c, _)| *c == j) {
            return Err(format!("Journal inconnu : « {j} ». Attendu : VT, AC, RG, CA ou PA."));
        }
        if j == "PA" && !avec_paie {
            return Err("Le journal de paie ne se lit qu'avec le droit de préparer ou valider la paie.".to_string());
        }
    }
    let a = crate::affectations::table_sur(base)?;
    let veut = |c: &str| journal.is_none_or(|j| j == c);
    let mut tout = Vec::new();
    if veut("VT") {
        tout.extend(ventes(base, &p, &a)?);
    }
    if veut("AC") {
        tout.extend(achats(base, &p, &a)?);
    }
    if veut("RG") {
        tout.extend(reglements(base, &p, &a)?);
    }
    if veut("CA") {
        tout.extend(caisse(base, &p, &a)?);
    }
    if avec_paie && veut("PA") {
        tout.extend(paie(base, &p, &a)?);
    }
    Ok(tout)
}

/// Pour l'ecran : chaque journal, ses ecritures et ses totaux.
pub fn lire_sur(base: &mut Base, du: String, au: String, journal: Option<String>, avec_paie: bool) -> Result<serde_json::Value, String> {
    let tout = ecritures_sur(base, &du, &au, journal.as_deref(), avec_paie)?;
    let mut libelles: HashMap<String, Option<String>> = HashMap::new();
    for e in &tout {
        for l in &e.lignes {
            if !libelles.contains_key(&l.compte) {
                let lib = crate::plan_comptable::libelle_sur(base, &l.compte)?;
                libelles.insert(l.compte.clone(), lib);
            }
        }
    }
    let journaux: Vec<serde_json::Value> = regles::JOURNAUX
        .iter()
        .filter(|(c, _)| journal.as_deref().is_none_or(|j| j == *c) && (avec_paie || *c != "PA"))
        .map(|(code, libelle)| {
            let e: Vec<Ecriture> = tout.iter().filter(|e| e.journal == *code).cloned().collect();
            let (d, c) = regles::totaux(&e);
            serde_json::json!({
                "code": code, "libelle": libelle, "ecritures": e,
                "total_debit": d, "total_credit": c,
            })
        })
        .collect();
    Ok(serde_json::json!({ "journaux": journaux, "comptes": libelles }))
}

/// L'export CSV, et un nom de fichier qui dit ce qu'il contient.
pub fn csv_sur(base: &mut Base, du: String, au: String, journal: Option<String>, avec_paie: bool) -> Result<serde_json::Value, String> {
    let tout = ecritures_sur(base, &du, &au, journal.as_deref(), avec_paie)?;
    let mut libelles: HashMap<String, String> = HashMap::new();
    for e in &tout {
        for l in &e.lignes {
            if !libelles.contains_key(&l.compte) {
                let lib = crate::plan_comptable::libelle_sur(base, &l.compte)?.unwrap_or_default();
                libelles.insert(l.compte.clone(), lib);
            }
        }
    }
    let contenu = regles::csv(&tout, &|n| libelles.get(n).cloned().unwrap_or_default());
    let nom = format!(
        "journaux_{}_{}_{}.csv",
        journal.as_deref().unwrap_or("tous"),
        du.chars().take(10).collect::<String>(),
        au.chars().take(10).collect::<String>()
    );
    Ok(serde_json::json!({ "nom_fichier": nom, "contenu": contenu, "lignes": tout.iter().map(|e| e.lignes.len()).sum::<usize>() }))
}
