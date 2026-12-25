//! Pièces commerciales — cycle complet client.
//!
//! Cycle :
//!   Devis/Proforma → Commande → Facture brouillon → Facture validée (= Vente)
//!   Commande → BL (optionnel, rare) → Facture brouillon → Facture validée
//!
//! Règles :
//!   - Une pièce ne peut être transférée qu'une seule fois (statut → 'transfere')
//!   - BL n'est jamais une vente
//!   - Facture créée toujours en 'brouillon'
//!   - Valider une facture = créer la vente (stock + caisse)

use crate::utils::maintenant_iso;

// =====================================================================
//  Numérotation
// =====================================================================

pub(crate) use crate::argent::reserver_numero;
pub(crate) use crate::argent::lire_lignes_raw;

// =====================================================================
//  Lire TOUTES les pièces client (page Pièces style Ciel)
// =====================================================================

pub fn lire_toutes_pieces_client(
    conn: &rusqlite::Connection,
    type_filtre: Option<String>,
    statut: Option<String>,
    recherche: Option<String>,
    date_debut: Option<String>,
    date_fin: Option<String>,
    montant_min: Option<i64>,
    montant_max: Option<i64>,
    impaye_seulement: Option<bool>,
    en_retard_seulement: Option<bool>,
    client_id: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {

    // Les filtres sont des parametres lies (?n), jamais du texte colle
    // dans le SQL : `valeurs[i]` repond a `?i+1`.
    let mut conditions = vec!["pc.tiers_type = 'client'".to_string()];
    let mut valeurs: Vec<String> = Vec::new();
    let mut lier = |conditions: &mut Vec<String>, gabarit: &str, v: String| {
        valeurs.push(v);
        conditions.push(gabarit.replace("?n", &format!("?{}", valeurs.len())));
    };

    if let Some(ref tf) = type_filtre {
        if tf == "devis" {
            conditions.push("pc.type_piece IN ('devis','proforma')".to_string());
        } else {
            lier(&mut conditions, "pc.type_piece = ?n", tf.clone());
        }
    }
    if let Some(ref s) = statut {
        lier(&mut conditions, "pc.statut = ?n", s.clone());
    }
    if let Some(ref r) = recherche {
        // Lot D.10 : aussi le code fige (le PAS-… d'un passant rattache a
        // un client, que son ticket porte toujours).
        lier(&mut conditions,
            "(pc.numero LIKE ?n OR c.nom LIKE ?n OR c.code LIKE ?n \
              OR COALESCE(pc.tiers_code, '') LIKE ?n \
              OR COALESCE(pc.reference, '') LIKE ?n)",
            format!("%{r}%"));
    }
    if let Some(ref dd) = date_debut {
        lier(&mut conditions, "pc.date_piece >= ?n", dd.clone());
    }
    if let Some(ref df) = date_fin {
        lier(&mut conditions, "pc.date_piece <= ?n", df.clone());
    }
    if let Some(ref cid) = client_id {
        lier(&mut conditions, "pc.tiers_id = ?n", cid.clone());
    }
    // Une facture dont la vente est irrecouvrable n'est plus un impaye
    // qu'on attend : elle ne figure ni dans « impayes » ni dans « en
    // retard ».
    if impaye_seulement == Some(true) {
        conditions.push(format!(
            "pc.statut NOT IN ('paye','annule','transfere') AND NOT {IRRECOUVRABLE_SQL}"
        ));
    }
    if en_retard_seulement == Some(true) {
        conditions.push(format!(
            "pc.date_echeance IS NOT NULL AND pc.date_echeance < date('now') \
             AND pc.statut NOT IN ('paye','annule','transfere') AND NOT {IRRECOUVRABLE_SQL}"
        ));
    }

    // Filtre montant appliqué après (HAVING ou sous-requête)
    let where_clause = conditions.join(" AND ");

    let sql = format!(
        "SELECT pc.id, pc.type_piece, pc.numero, pc.statut,
                pc.date_piece, pc.date_echeance, pc.remise_globale, pc.note,
                c.id as tiers_id, c.nom as tiers_nom, c.code as tiers_code,
                CAST(COALESCE(
                  (SELECT SUM(lp.montant_ht)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0
                ) AS INTEGER) as total_ht,
                CAST(COALESCE(
                  (SELECT SUM(lp.montant_tva)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0
                ) AS INTEGER) as total_tva,
                -- Encaisse : via la vente liee (client) ou via les
                -- paiements imputes a la piece (fournisseur).
                CAST(COALESCE(
                  (SELECT SUM(pa.montant) FROM paiement pa
                   JOIN vente ve ON ve.id = pa.vente_id
                   WHERE ve.piece_id = pc.id)
                  , 0) + COALESCE(
                  (SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                   WHERE pf.piece_id = pc.id)
                  , 0) AS INTEGER) as total_paye,
                u.nom as auteur_nom,
                pc.piece_origine_id,
                -- Un AVC ne recoit jamais de paiement : son « reste »
                -- est le credit encore ouvert, pas un impaye (bug #8).
                CAST(COALESCE(
                  (SELECT SUM(av.montant) FROM avoir av
                   WHERE av.piece_id = pc.id AND av.statut = 'ouvert')
                  , 0) AS INTEGER) as credit_ouvert,
                -- Axe livraison, independant du paiement : c'est lui qui
                -- rend representable le cas « paye non livre ».
                COALESCE((SELECT SUM(lp.quantite_livree)
                          FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0),
                COALESCE((SELECT SUM(lp.quantite)
                          FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0),
                -- 19 : la reference du tiers (le numero du fournisseur sur
                -- SA facture). Ajoutee EN DERNIER : les indices 0..18 que
                -- les quatre lectures attendent ne bougent pas.
                pc.reference,
                -- 20 : la vente derriere la piece est-elle irrecouvrable ?
                -- Un entier, pas un booleen : PostgreSQL rend un bool sur
                -- EXISTS nu, SQLite un entier — CASE met les deux d'accord.
                CASE WHEN EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = pc.id AND v.statut = 'irrecouvrable') THEN 1 ELSE 0 END,
                -- 21..24 : les retours (coeur::pieces::etat_retour) et
                -- la dette qu'ils ont eteinte.
                {}
         FROM piece_commerciale pc
         JOIN client c ON c.id = pc.tiers_id
         LEFT JOIN utilisateur u ON u.id = pc.auteur_id
         WHERE {}
         ORDER BY pc.date_piece DESC, pc.cree_le DESC",
        RETOURS_SQL, where_clause
    );

    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;

    let remisees = lignes_remisees(conn, "client")?;
    let rows: Vec<serde_json::Value> = stmt.query_map(rusqlite::params_from_iter(valeurs.iter()), |row| {
        let total_ht: i64 = row.get(11)?;
        let total_paye: i64 = row.get(13)?;
        let remise_g: f64 = row.get(6).unwrap_or(0.0);
        let TotauxListe { net: total_net, tva: total_tva, remise: remise_mt, ttc: total_ttc_calc } = totaux_de_liste(
            total_ht, row.get(12)?, remisees.get(&row.get::<_, String>(0)?), remise_g, row.get(23).unwrap_or(0));
        let type_piece: String = row.get(1)?;
        // Le reste d'un AVC est le credit non consomme. `total_paye`
        // y vaut zero pour toujours : ni `paiement` (aucune vente liee)
        // ni `paiement_fournisseur` ne s'imputent a un avoir client.
        let reste = if type_piece == "avoir_client" {
            row.get::<_, i64>(16).unwrap_or(0)
        } else {
            crate::coeur::calcul::reste_exigible(total_ttc_calc, total_paye)
        };
        Ok(serde_json::json!({
            "id":               row.get::<_,String>(0)?,
            "type_piece":       type_piece.clone(),
            "numero":           row.get::<_,String>(2)?,
            "statut":           row.get::<_,String>(3)?,
            "date_piece":       row.get::<_,String>(4)?,
            "date_echeance":    row.get::<_,Option<String>>(5)?,
            "remise_globale":   remise_g,
            "note":             row.get::<_,Option<String>>(7)?,
            "tiers_id":         row.get::<_,String>(8)?,
            "tiers_nom":        row.get::<_,String>(9)?,
            "tiers_code":       row.get::<_,String>(10)?,
            "total_ht":         total_ht,
            "total_tva":        total_tva,
            "remise_montant":   remise_mt,
            "total_net":        total_net,
            "total_ttc":        total_ttc_calc,
            "total_paye":       total_paye,
            "reste":            reste,
            // Index decales de 1 : total_paye s'est insere en 13.
            "auteur_nom":       row.get::<_,Option<String>>(14)?,
            "piece_origine_id": row.get::<_,Option<String>>(15)?,
            // 16 = credit_ouvert, deja lu plus haut pour les AVC.
            "etat_livraison":   crate::livraisons::etat(
                                  row.get::<_,f64>(17).unwrap_or(0.0),
                                  row.get::<_,f64>(18).unwrap_or(0.0)),
            "reference":        row.get::<_,Option<String>>(19)?,
            "irrecouvrable":    row.get::<_,i64>(20).unwrap_or(0) != 0,
            "retour":           retours_de_liste(
                                  row.get::<_,i64>(21).unwrap_or(0),
                                  row.get::<_,i64>(22).unwrap_or(0),
                                  row.get::<_,i64>(23).unwrap_or(0),
                                  row.get::<_,i64>(24).unwrap_or(0),
                                  row.get::<_,i64>(25).unwrap_or(0)),
            "encaisse":         encaisse_de_liste(total_paye, row.get::<_,i64>(24).unwrap_or(0)),
        }))
    }).map_err(|e| e.to_string())?
    .filter_map(|r| r.ok())
    .filter(|p| {
        // Filtre montant post-requête
        let net = p["total_net"].as_i64().unwrap_or(0);
        let ok_min = montant_min.map(|m| net >= m).unwrap_or(true);
        let ok_max = montant_max.map(|m| net <= m).unwrap_or(true);
        ok_min && ok_max
    })
    .collect();

    Ok(rows)
}

use crate::coeur::pieces::{totaux, LigneDeTotal, TotauxPiece};

/// Les totaux d'une ligne de liste : ceux du papier (I2).
struct TotauxListe {
    net: i64,
    tva: i64,
    remise: i64,
    ttc: i64,
}

/// Sans remise globale, la liste additionne ce qui est ecrit ; avec, il
/// faut les lignes (`remisees`), parce que la remise baisse aussi la TVA.
/// Une facture deja vendue vaut sa vente (`vendu`) : c'est elle qui fait
/// la creance.
fn totaux_de_liste(ht: i64, tva: i64, remisees: Option<&Vec<LigneDeTotal>>, remise_g: f64, vendu: i64) -> TotauxListe {
    let (net, tva) = match remisees {
        Some(lignes) => {
            let t = totaux(lignes, remise_g);
            (t.net, t.tva)
        }
        None => (ht, tva),
    };
    TotauxListe { net, tva, remise: ht - net, ttc: total_du(net + tva, vendu) }
}

/// Ce que vaut une piece : sa vente quand elle en a une, son calcul sinon.
///
/// Les deux sont egaux depuis le lot 8 (A9). Une facture validee avant
/// garde le total de sa vente — celui que le client a recu et regle.
fn total_du(calcule: i64, vendu: i64) -> i64 {
    if vendu > 0 { vendu } else { calcule }
}

/// Le recapitulatif de TVA du papier (H1). Les cles sont celles d'une
/// ligne : `coeur::lecture` masque deja leurs montants sur une piece
/// fournisseur.
fn recap_par_taux(t: &TotauxPiece) -> Vec<serde_json::Value> {
    t.par_taux
        .iter()
        .map(|x| serde_json::json!({ "taux": x.taux, "montant_ht": x.ht, "montant_tva": x.tva }))
        .collect()
}

/// Les lignes d'une piece, lues pour ses totaux.
fn lignes_de_total(lignes: &[serde_json::Value]) -> Vec<LigneDeTotal> {
    lignes
        .iter()
        .map(|l| LigneDeTotal {
            ht: l["montant_ht"].as_i64().unwrap_or(0),
            tva: l["montant_tva"].as_i64().unwrap_or(0),
            taux: l["taux_tva"].as_f64().unwrap_or(0.0),
        })
        .collect()
}

type Remisees = std::collections::HashMap<String, Vec<LigneDeTotal>>;

/// Les lignes des pieces qui ont une remise globale, cote fenetre.
fn lignes_remisees(conn: &rusqlite::Connection, tiers_type: &str) -> Result<Remisees, String> {
    let mut st = conn
        .prepare(
            "SELECT lp.piece_id, lp.montant_ht, lp.montant_tva, lp.taux_tva
             FROM ligne_piece lp JOIN piece_commerciale pc ON pc.id = lp.piece_id
             WHERE pc.remise_globale <> 0 AND pc.tiers_type = ?1",
        )
        .map_err(|e| e.to_string())?;
    let mut par_piece = Remisees::new();
    let lignes = st
        .query_map(rusqlite::params![tiers_type], |r| {
            Ok((r.get::<_, String>(0)?, LigneDeTotal { ht: r.get(1)?, tva: r.get(2)?, taux: r.get(3)? }))
        })
        .map_err(|e| e.to_string())?;
    for l in lignes {
        let (piece, ligne) = l.map_err(|e| e.to_string())?;
        par_piece.entry(piece).or_default().push(ligne);
    }
    Ok(par_piece)
}

/// Les lignes des pieces du dossier qui ont une remise globale.
fn lignes_remisees_sur(base: &mut Base, tiers_type: &str) -> Result<Remisees, String> {
    let dossier = base.dossier().to_string();
    let lignes = base
        .lire_plusieurs(
            "SELECT lp.piece_id, CAST(lp.montant_ht AS BIGINT), CAST(lp.montant_tva AS BIGINT), lp.taux_tva
             FROM ligne_piece lp JOIN piece_commerciale pc ON pc.id = lp.piece_id
             WHERE pc.remise_globale <> 0 AND pc.tiers_type = ?1 AND pc.dossier_id = ?2",
            &parametres![tiers_type, dossier],
            |r| Ok((r.get::<String>(0)?, LigneDeTotal { ht: r.get::<i64>(1)?, tva: r.get::<i64>(2)?, taux: r.get::<f64>(3)? })),
        )
        .map_err(|e| e.0)?;
    let mut par_piece = Remisees::new();
    for (piece, ligne) in lignes {
        par_piece.entry(piece).or_default().push(ligne);
    }
    Ok(par_piece)
}

// =====================================================================
//  Lire pièces d'un client spécifique (fiche client)
// =====================================================================

pub fn lire_pieces_client(
    conn: &rusqlite::Connection,
    client_id: String,
    type_filtre: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {
    lire_toutes_pieces_client(
        conn, type_filtre, None, None,
        None, None, None, None, None, None,
        Some(client_id),
    )
}

// =====================================================================
//  Lire les lignes d'une pièce
// =====================================================================

pub fn lire_lignes_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
) -> Result<Vec<serde_json::Value>, String> {
    // `tiers_type` sur chaque ligne (lot C.7) : c'est ce qui permet au
    // serveur de masquer les prix d'une piece FOURNISSEUR a qui n'a pas
    // le droit de les lire (`coeur::lecture`), sans toucher a ceux d'une
    // piece client.
    let mut stmt = conn.prepare(
        "SELECT lp.id, lp.article_id, a.nom,
                lp.unite_vente_id, uv.libelle, uv.facteur,
                lp.quantite, lp.prix_unitaire,
                lp.remise_pct, lp.remise_montant,
                lp.taux_tva, lp.montant_tva, lp.montant_ht,
                pc.tiers_type
         FROM ligne_piece lp
         JOIN piece_commerciale pc ON pc.id = lp.piece_id
         JOIN article a ON a.id = lp.article_id
         JOIN unite_vente uv ON uv.id = lp.unite_vente_id
         WHERE lp.piece_id = ?1 ORDER BY lp.cree_le"
    ).map_err(|e| e.to_string())?;

    let x = stmt.query_map(rusqlite::params![piece_id], |row| {
        Ok(serde_json::json!({
            "id":             row.get::<_,String>(0)?,
            "article_id":     row.get::<_,String>(1)?,
            "article_nom":    row.get::<_,String>(2)?,
            "unite_vente_id":       row.get::<_,String>(3)?,
            "unite_libelle":  row.get::<_,String>(4)?,
            "facteur":        row.get::<_,f64>(5)?,
            "quantite":       row.get::<_,f64>(6)?,
            "prix_unitaire":  row.get::<_,i64>(7)?,
            "remise_pct":     row.get::<_,f64>(8)?,
            "remise_montant": row.get::<_,i64>(9)?,
            "taux_tva":       row.get::<_,f64>(10)?,
            "montant_tva":    row.get::<_,i64>(11)?,
            "montant_ht":     row.get::<_,i64>(12)?,
            "tiers_type":     row.get::<_,String>(13)?,
        }))
    }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
    Ok(x)
}

// =====================================================================
//  Créer une pièce
// =====================================================================

/// Depot a inscrire sur une piece : celui demande, sinon le defaut.
///
/// Une piece SANS depot fait retomber `valider_facture` sur le depot
/// par defaut : une facture etablie a Djelibougou sortait la
/// marchandise du magasin central. Toute piece porte donc desormais
/// son depot des sa creation.
pub fn depot_de_piece(
    conn: &rusqlite::Connection,
    demande: Option<String>,
) -> Option<String> {
    if let Some(d) = demande.filter(|d| !d.is_empty()) {
        let existe: Option<String> = conn.query_row(
            "SELECT id FROM depot WHERE id = ?1 AND actif = 1",
            rusqlite::params![d], |r| r.get(0),
        ).ok();
        if existe.is_some() { return existe; }
    }
    conn.query_row(
        "SELECT id FROM depot WHERE est_defaut = 1 AND actif = 1 LIMIT 1",
        [], |r| r.get(0),
    ).ok()
}

#[derive(serde::Deserialize)]
pub struct LignePieceInput {
    pub article_id: String,
    pub unite_vente_id: String,
    pub quantite: f64,
    pub prix_unitaire: i64,
    pub remise_pct: f64,
    pub taux_tva: f64,
}

/// D68 : pas de TVA sur une piece client quand la boutique l'a coupee.
/// L'avoir fait exception : il rend la TVA d'une vente d'avant.
fn verifier_tva_piece(boutique: Option<i64>, type_piece: &str, lignes: &[LignePieceInput]) -> Result<(), String> {
    use crate::coeur::tva::{exiger_sans_tva, TAUX_A_ZERO};
    if type_piece == "avoir_client" {
        return Ok(());
    }
    lignes.iter().try_for_each(|l| exiger_sans_tva(boutique, l.taux_tva, TAUX_A_ZERO))
}

/// D27 : quantite positive, prix positif ou nul, remise entre 0 et 100.
/// Une piece sans ligne reste permise (avoir accorde, K7).
fn verifier_lignes_piece(lignes: &[LignePieceInput]) -> Result<(), String> {
    for l in lignes {
        crate::coeur::saisie::verifier_ligne(l.quantite, 1.0, l.prix_unitaire)?;
        crate::coeur::saisie::verifier_remise_pct(l.remise_pct)?;
        crate::coeur::saisie::verifier_taux(l.taux_tva)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn creer_piece(
    conn: &rusqlite::Connection,
    client_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    // Depot ou la piece est etablie. Absent -> depot par defaut.
    depot_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    creer_piece_sur(
        &conn, client_id, type_piece, lignes, remise_globale, date_echeance, note, piece_origine_id, depot_id, date_piece,
    )
}

/// Logique de `creer_piece`, sur une connexion quelconque.
///
/// Separee de la commande pour etre jouable sur une base de test :
/// les scenarios de `tests_multi_depot` verifient ce que le SQL fait
/// reellement a la base, ce qu'aucun test de formule ne montre.
#[allow(clippy::too_many_arguments)]
pub fn creer_piece_sur(
    conn: &rusqlite::Connection,
    client_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    depot_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    verifier_lignes_piece(&lignes)?;
    verifier_tva_piece(crate::assistant::tva_boutique(conn), &type_piece, &lignes)?;
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);
    let depot = depot_de_piece(&conn, depot_id);
    let now = maintenant_iso();
    let (date_piece, _) = crate::argent::date_de_la_piece(&now, date_piece.as_deref())?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let numero = reserver_numero(&conn, &type_piece)?;
    let remise_g = remise_globale.unwrap_or(0.0);

    // Statut initial selon le type
    let statut = match type_piece.as_str() {
        "devis" | "proforma"   => "brouillon",
        "commande_client"      => "brouillon",
        // Un BL cree a la main se PREPARE : rien ne sort tant qu'il
        // n'est pas emis (coeur::pieces::constate_le_stock).
        "bon_livraison"        => "brouillon",
        "facture"              => "brouillon", // toujours brouillon
        "avoir_client"         => "emis",
        _                      => "brouillon",
    };

    conn.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,?2,?3,?4,'client',?5,?14,?6,?7,?8,?9,?10,?11,?12,?13,'app')",
        rusqlite::params![
            piece_id, type_piece, numero, statut,
            client_id, piece_origine_id, auteur,
            date_piece, date_echeance, remise_g, note, now, now, depot
        ],
    ).map_err(|e| e.to_string())?;

    inserer_lignes(&conn, &piece_id, &lignes, &now)?;

    // Un AVC cree a la main est un GESTE COMMERCIAL : remise accordee
    // apres coup, erreur de facturation, dedommagement. Aucune
    // marchandise n'est rendue, donc aucun retour ne passe par ici —
    // c'etait pourtant le seul chemin qui creait du credit.
    //
    // Sans ces lignes, le client repartait avec un document de
    // 50 000 F et rien a depenser : la piece existait, le credit non.
    if type_piece == "avoir_client" {
        let montant: i64 = conn.query_row(
            "SELECT CAST(COALESCE(SUM(montant_ht + montant_tva), 0) AS INTEGER)
             FROM ligne_piece WHERE piece_id = ?1",
            rusqlite::params![piece_id], |r| r.get(0),
        ).unwrap_or(0);

        if montant > 0 {
            conn.execute(
                "INSERT INTO avoir
                 (id, client_id, piece_id, montant, statut, cree_le, origine)
                 VALUES (?1, ?2, ?3, ?4, 'ouvert', ?5, 'geste_commercial')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), client_id, piece_id,
                    montant, now
                ],
            ).map_err(|e| e.to_string())?;
        }
    }

    Ok(serde_json::json!({
        "id": piece_id, "numero": numero, "statut": statut,
    }))
}

pub fn inserer_lignes(
    conn: &rusqlite::Connection,
    piece_id: &str,
    lignes: &[LignePieceInput],
    now: &str,
) -> Result<(), String> {
    for ligne in lignes {
        let montant_brut = (ligne.prix_unitaire as f64 * ligne.quantite).round() as i64;
        let remise_mt = (montant_brut as f64 * ligne.remise_pct / 100.0).round() as i64;
        let montant_ht = montant_brut - remise_mt;
        let montant_tva = (montant_ht as f64 * ligne.taux_tva).round() as i64;

        conn.execute(
            "INSERT INTO ligne_piece
             (id, piece_id, article_id, unite_vente_id, quantite,
              prix_unitaire, remise_pct, remise_montant,
              taux_tva, montant_tva, montant_ht, cree_le)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                piece_id, ligne.article_id, ligne.unite_vente_id,
                ligne.quantite, ligne.prix_unitaire,
                ligne.remise_pct, remise_mt,
                ligne.taux_tva, montant_tva, montant_ht, now
            ],
        ).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// =====================================================================
//  Convertir une pièce → pièce suivante (1 seul transfert autorisé)
// =====================================================================

/// Numéro d'une pièce déjà issue de `piece_id`, s'il en existe une.
///
/// C'est le second verrou anti-doublon (voir `coeur::pieces::peut_transferer`) :
/// il regarde ce qui existe réellement en base, pas seulement le statut
/// que la source porte.
///
/// Deux exclusions volontaires :
///   - les pièces annulées : une facture annulée doit laisser sa commande
///     refacturable, sinon une erreur de saisie condamne la commande ;
///   - les avoirs : un AVC/AVF pointe sur la pièce qu'il corrige, ce n'est
///     pas un transfert. Les compter bloquerait une pièce sur sa propre
///     correction.
pub fn descendant_actif(conn: &rusqlite::Connection, piece_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT numero FROM piece_commerciale
         WHERE piece_origine_id = ?1
           AND statut <> 'annule'
           AND type_piece NOT IN ('avoir_client','avoir_fournisseur')
         ORDER BY cree_le LIMIT 1",
        rusqlite::params![piece_id],
        |r| r.get::<_, String>(0),
    ).ok()
}

/// Le stock de cette piece est-il confie a un bon en amont ?
///
/// Depuis que la livraison deplace le stock, une piece n'a plus le
/// droit de le bouger deux fois. La regle est simple et physique :
/// **le stock bouge une fois, au premier document qui constate le
/// mouvement reel**.
///
/// - une facture qui descend d'un bon de livraison ne sort RIEN : la
///   marchandise part par le bon, au fur et a mesure des livraisons ;
/// - une facture sans bon en amont sort le stock elle-meme, comme
///   avant. C'est le cas de toutes les pieces deja en base, et du
///   commercant qui remet la marchandise au comptoir.
///
/// Consequence assumee : un bon facture mais pas encore livre laisse la
/// marchandise en magasin. C'est vrai — elle n'est pas partie.
///
/// On remonte `piece_origine_id`, avec un plafond : une base modifiee a
/// la main pourrait contenir un cycle, et une boucle infinie ici
/// bloquerait la caisse.
pub fn stock_confie_a_un_bon(conn: &rusqlite::Connection, piece_id: &str) -> bool {
    const BONS: [&str; 2] = ["bon_livraison", "bon_reception"];
    let mut courant = piece_id.to_string();
    for _ in 0..8 {
        let parent: Option<(String, String)> = conn
            .query_row(
                "SELECT p.id, p.type_piece
                 FROM piece_commerciale c
                 JOIN piece_commerciale p ON p.id = c.piece_origine_id
                 WHERE c.id = ?1",
                rusqlite::params![courant],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        match parent {
            Some((id, type_parent)) => {
                if BONS.contains(&type_parent.as_str()) {
                    return true;
                }
                courant = id;
            }
            None => return false,
        }
    }
    false
}

/// Meme regle que `stock_confie_a_un_bon`, sur l'un ou l'autre moteur.
///
/// Pour `valider_facture_sur_base`. `piece_commerciale` est cloisonnee :
/// le filtre de dossier compte ici comme ailleurs — remonter la chaine
/// des pieces d'une autre societe rendrait un verdict sur des pieces
/// qui n'existent pas pour ce dossier.
/// La reference du TIERS sur une piece : le numero que le fournisseur
/// porte sur sa propre facture.
///
/// Notre `numero` est a nous — il ne dit rien au fournisseur quand on
/// l'appelle pour contester une ligne. La reference se pose a tout
/// moment, y compris apres validation : le papier arrive souvent apres
/// la marchandise.
///
/// Vide = on retire la reference. On n'ecrit pas une chaine vide, qui
/// se lirait comme « une reference existe, elle est vide ».
pub fn definir_reference_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
    reference: Option<String>,
) -> Result<(), String> {
    let valeur = reference.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let n = conn
        .execute(
            "UPDATE piece_commerciale SET reference = ?1, modifie_le = ?2 WHERE id = ?3",
            rusqlite::params![valeur, maintenant_iso(), piece_id],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("Pièce introuvable".to_string());
    }
    Ok(())
}

/// Meme geste, sur `Base`.
pub fn definir_reference_piece_sur_base(
    base: &mut crate::base::Base,
    piece_id: String,
    reference: Option<String>,
) -> Result<(), String> {
    let valeur = reference.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let dossier = base.dossier().to_string();
    let n = base
        .executer(
            "UPDATE piece_commerciale SET reference = CAST(?1 AS TEXT), modifie_le = ?2
             WHERE id = ?3 AND dossier_id = ?4",
            &crate::parametres![valeur, maintenant_iso(), piece_id, dossier],
        )
        .map_err(|e| e.0)?;
    if n == 0 {
        return Err("Pièce introuvable".to_string());
    }
    Ok(())
}

pub fn stock_confie_a_un_bon_sur(base: &mut impl crate::base::Acces, dossier: &str, piece_id: &str) -> bool {
    const BONS: [&str; 2] = ["bon_livraison", "bon_reception"];
    let mut courant = piece_id.to_string();
    for _ in 0..8 {
        let parent: Option<(String, String)> = base
            .lire_une(
                "SELECT p.id, p.type_piece
                 FROM piece_commerciale c
                 JOIN piece_commerciale p ON p.id = c.piece_origine_id
                 WHERE c.id = ?1 AND c.dossier_id = ?2 AND p.dossier_id = ?2",
                &crate::parametres![courant, dossier],
                |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
            )
            .ok()
            .flatten();
        match parent {
            Some((id, type_parent)) => {
                if BONS.contains(&type_parent.as_str()) {
                    return true;
                }
                courant = id;
            }
            None => return false,
        }
    }
    false
}

pub fn convertir_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
    nouveau_type: String,
) -> Result<serde_json::Value, String> {

    // Vérifier la pièce source
    let (client_id, type_src, statut_src, remise_g, date_ech, note, depot_src):
        (String, String, String, f64, Option<String>, Option<String>, Option<String>) =
        conn.query_row(
            "SELECT tiers_id, type_piece, statut, remise_globale, date_echeance,
                    note, depot_id
             FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,
                    r.get(5)?, r.get(6)?)),
        ).map_err(|_| "Pièce introuvable".to_string())?;

    // Le depot suit la chaine : un devis etabli a Djelibougou donne une
    // facture de Djelibougou, qui sortira le stock de la-bas.
    let depot = depot_de_piece(&conn, depot_src);

    // Un seul transfert par pièce — statut ET descendant réel.
    let deja = descendant_actif(&conn, &piece_id);
    crate::coeur::pieces::peut_transferer(&statut_src, deja.as_deref())?;
    crate::coeur::pieces::peut_transferer_un_bon(&type_src, &statut_src)?;

    // Transitions autorisées
    let ok = match (type_src.as_str(), nouveau_type.as_str()) {
        ("devis",           "commande_client") => true,
        ("proforma",        "commande_client") => true,
        ("devis",           "facture")         => true, // raccourci direct
        ("proforma",        "facture")         => true,
        ("commande_client", "bon_livraison")   => true,
        ("commande_client", "facture")         => true,
        ("bon_livraison",   "facture")         => true,

        // Cote fournisseur, le miroir exact du cote client :
        //   BCF -> BRF          comme devis -> commande, paperasse pure ;
        //   BRF -> FAF          comme BL -> facture, et la FAF nait en
        //                       BROUILLON.
        //
        // BRF -> FAF etait refusee jusqu'ici, et pour une bonne raison :
        // une conversion generique creait une facture sans dette ni
        // decaissement — dette fantome, risque de payer deux fois au
        // reglement. Ce n'est plus le cas : la FAF nait en brouillon et
        // ne produit ses effets qu'a `achats::valider_facture_fournisseur`,
        // exactement comme une facture client a `valider_facture`.
        ("bon_commande_fournisseur", "bon_reception")     => true,
        ("bon_reception",            "facture_fournisseur") => true,

        _ => false,
    };

    if !ok {
        return Err(format!(
            "Conversion {} → {} non autorisée", type_src, nouveau_type
        ));
    }

    // Lire les lignes source
    let lignes = lire_lignes_raw(&conn, &piece_id)?;

    let now = maintenant_iso();
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);

    // Archiver la pièce source → statut 'transfere'
    conn.execute(
        "UPDATE piece_commerciale SET statut = 'transfere', modifie_le = ?1
         WHERE id = ?2",
        rusqlite::params![now, piece_id],
    ).map_err(|e| e.to_string())?;

    // Créer la nouvelle pièce
    let nouvelle_id = uuid::Uuid::new_v4().to_string();
    let numero = reserver_numero(&conn, &nouveau_type)?;

    // La facture est toujours créée en brouillon
    let statut_nouveau = match nouveau_type.as_str() {
        "commande_client" => "brouillon",
        "bon_livraison"   => "emis",
        "facture"         => "brouillon", // jamais validee automatiquement
        "avoir_client"    => "emis",
        // BRF : les prix du BCF sont indicatifs, ceux factures par le
        // fournisseur different presque toujours -> brouillon modifiable
        // le temps de comparer commande vs recu, avant facturation.
        "bon_reception"   => "brouillon",
        // Jamais validee automatiquement, comme la facture client : la
        // dette et le decaissement demandent un geste explicite.
        "facture_fournisseur" => "brouillon",
        "avoir_fournisseur"   => "emis",
        _                 => "brouillon",
    };

    conn.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,?2,?3,?4,
         CASE WHEN ?2 IN ('bon_commande_fournisseur','bon_reception',
                          'facture_fournisseur','avoir_fournisseur')
              THEN 'fournisseur' ELSE 'client' END,
         ?5,?14,?6,?7,?8,?9,?10,?11,?12,?13,'app')",
        rusqlite::params![
            nouvelle_id, nouveau_type, numero, statut_nouveau,
            client_id, piece_id, auteur,
            now, date_ech, remise_g, note, now, now, depot
        ],
    ).map_err(|e| e.to_string())?;

    inserer_lignes_raw(&conn, &nouvelle_id, &lignes, &now)?;
    recopier_colonnes(&conn, &piece_id, &nouvelle_id)?;

    // Emettre un BL, c'est constater que la marchandise part : il nait
    // donc entierement livre. Sans cela, creer un bon de livraison par
    // ce chemin laissait la piece a « rien de livre », alors que
    // l'action combinee (commande -> BL + facture) la marquait —  deux
    // gestes voisins, deux resultats differents.
    //
    // Depuis que le bon deplace le stock, ce raccourci doit passer par
    // le MEME chemin que la saisie ligne a ligne : sinon le bon se dit
    // livre sans que rien ne sorte du magasin.
    if nouveau_type == "bon_livraison" {
        crate::livraisons::marquer_entierement_livre(&conn, &nouvelle_id)?;
    }

    // Facture issue d'un BL : elle herite de l'etat livre, sinon on
    // facturerait une marchandise deja partie en affichant « rien de
    // livre ». Report en bloc, et seulement si le BL source est
    // entierement livre — c'est son cas normal. S'il a ete ramene a du
    // partiel a la main, la facture nait a zero et se corrige au meme
    // endroit, plutot que d'inventer un appariement ligne a ligne que
    // l'ordre de lecture ne garantit pas.
    if nouveau_type == "facture" && type_src == "bon_livraison" {
        let (livree, commandee): (f64, f64) = conn.query_row(
            "SELECT COALESCE(SUM(quantite_livree), 0), COALESCE(SUM(quantite), 0)
             FROM ligne_piece WHERE piece_id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap_or((0.0, 0.0));

        if crate::livraisons::etat(livree, commandee) == "livre" {
            conn.execute(
                "UPDATE ligne_piece SET quantite_livree = quantite WHERE piece_id = ?1",
                rusqlite::params![nouvelle_id],
            ).ok();
        }
    }

    // Journaliser
    conn.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'piece_convertie','piece_commerciale',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            nouvelle_id, auteur,
            format!(r#"{{"source":"{}","destination":"{}","numero":"{}"}}"#,
                piece_id, nouvelle_id, numero),
            now
        ],
    ).ok();

    Ok(serde_json::json!({
        "id":         nouvelle_id,
        "numero":     numero,
        "statut":     statut_nouveau,
        "type_piece": nouveau_type,
    }))
}

// =====================================================================
//  Commande → bon de livraison ET facture, en une fois
// =====================================================================

/// Produit les DEUX documents d'un coup depuis une commande client.
///
/// C'est le cas courant : la marchandise part avec sa facture. En
/// passant par `convertir_piece`, il fallait choisir — la commande
/// bascule en 'transfere' au premier transfert, donc l'autre document
/// devenait inatteignable.
///
/// La chaîne est conservée : commande → BL → facture. Chaque pièce
/// pointe sur celle dont elle découle, ce qui permet de remonter de la
/// facture jusqu'à la commande d'origine.
///
/// Aucun effet sur le stock ni sur la caisse : le BL est un document,
/// et la facture ne produit ses effets qu'à `valider_facture`.
pub fn convertir_commande_en_livraison_et_facture(
    conn: &mut rusqlite::Connection,
    piece_id: String,
) -> Result<serde_json::Value, String> {

    let (client_id, type_src, statut_src, remise_g, date_ech, note, depot_src):
        (String, String, String, f64, Option<String>, Option<String>, Option<String>) =
        conn.query_row(
            "SELECT tiers_id, type_piece, statut, remise_globale, date_echeance,
                    note, depot_id
             FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,
                    r.get(5)?, r.get(6)?)),
        ).map_err(|_| "Pièce introuvable".to_string())?;

    // BL et facture heritent du depot de la commande.
    let depot = depot_de_piece(&conn, depot_src);

    if type_src != "commande_client" {
        return Err(
            "Seule une commande client produit un bon de livraison et une \
             facture ensemble.".to_string()
        );
    }
    let deja = descendant_actif(&conn, &piece_id);
    crate::coeur::pieces::peut_transferer(&statut_src, deja.as_deref())?;

    let lignes = lire_lignes_raw(&conn, &piece_id)?;
    if lignes.is_empty() {
        return Err("Cette commande n'a aucune ligne".to_string());
    }

    let now = maintenant_iso();
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);

    let tx = conn.transaction().map_err(|e| e.to_string())?;

    // Reserve DANS la transaction : si l'enregistrement echoue plus
    // bas, le retour arriere annule aussi l'increment, et la serie
    // n'a pas de trou.
    // Deux series distinctes, BL et FAC : elles ne se marchent pas
    // dessus, chacune a son compteur.
    let numero_bl = reserver_numero(&tx, "bon_livraison")?;
    let numero_fac = reserver_numero(&tx, "facture")?;

    let bl_id = uuid::Uuid::new_v4().to_string();
    let fac_id = uuid::Uuid::new_v4().to_string();

    // ---- 1. Bon de livraison, issu de la commande ----
    // Il naît 'transfere', pas 'emis' : la facture qui le suit est créée
    // dans la même transaction, donc ce BL a déjà donné tout ce qu'il
    // avait à donner. Le laisser 'emis' le rendait refacturable — un
    // second « → Facture » sur ce BL facturait la marchandise deux fois.
    // Ni l'impression ni la saisie des quantités livrées n'en dépendent.
    tx.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,'bon_livraison',?2,'transfere','client',?3,?12,?4,?5,?6,?7,?8,?9,?10,?11,'app')",
        rusqlite::params![
            bl_id, numero_bl, client_id, piece_id, auteur,
            now, date_ech, remise_g, note, now, now, depot
        ],
    ).map_err(|e| e.to_string())?;
    inserer_lignes_raw(&tx, &bl_id, &lignes, &now)?;
    recopier_colonnes(&tx, &piece_id, &bl_id)?;

    // ---- 2. Facture, issue du BL ----
    // Brouillon : elle ne produit ses effets qu'à `valider_facture`, où
    // le mode de règlement est choisi. La créer validée court-circuiterait
    // le stock et la caisse.
    tx.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,'facture',?2,'brouillon','client',?3,?12,?4,?5,?6,?7,?8,?9,?10,?11,'app')",
        rusqlite::params![
            fac_id, numero_fac, client_id, bl_id, auteur,
            now, date_ech, remise_g, note, now, now, depot
        ],
    ).map_err(|e| e.to_string())?;
    inserer_lignes_raw(&tx, &fac_id, &lignes, &now)?;
    recopier_colonnes(&tx, &piece_id, &fac_id)?;

    // ---- 3. Axe livraison ----
    // Emettre un BL, c'est declarer que la marchandise part. La facture
    // nait donc entierement livree, sinon elle s'afficherait « rien de
    // livre » alors qu'un bon de livraison vient d'etre imprime pour
    // elle. Reste corrigeable a la main (ModalLivraison) si le depart
    // se fait en plusieurs fois.
    //
    // Meme chemin que la saisie ligne a ligne : c'est lui qui sort la
    // marchandise du magasin pour le BL. La facture, elle, ne fait
    // qu'heriter de l'etat — elle ne constate aucun mouvement, donc
    // `marquer_entierement_livre` n'ecrit rien pour elle.
    for id in [&bl_id, &fac_id] {
        crate::livraisons::marquer_entierement_livre(&tx, id)?;
    }

    // ---- 4. Fermer la commande ----
    tx.execute(
        "UPDATE piece_commerciale SET statut = 'transfere', modifie_le = ?1
         WHERE id = ?2",
        rusqlite::params![now, piece_id],
    ).map_err(|e| e.to_string())?;

    tx.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'commande_livree_facturee','piece_commerciale',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(), piece_id, auteur,
            format!(r#"{{"bon_livraison":"{}","facture":"{}"}}"#,
                numero_bl, numero_fac),
            now
        ],
    ).ok();

    tx.commit().map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "bon_livraison": { "id": bl_id,  "numero": numero_bl },
        "facture":       { "id": fac_id, "numero": numero_fac },
    }))
}

// Helpers lignes raw pour la conversion

/// D58 : une piece nee d'une autre (conversion, duplicata, avoir
/// d'annulation) garde les colonnes de sa source — NULL reste NULL, elle
/// suit alors son genre. Recopie seulement : tous les genres a lignes
/// ont le meme catalogue.
fn recopier_colonnes(conn: &rusqlite::Connection, source: &str, cible: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE piece_commerciale
         SET colonnes = (SELECT colonnes FROM piece_commerciale WHERE id = ?1)
         WHERE id = ?2",
        rusqlite::params![source, cible],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn inserer_lignes_raw(
    conn: &rusqlite::Connection,
    piece_id: &str,
    lignes: &[(String, String, f64, i64, f64, f64)],
    now: &str,
) -> Result<(), String> {
    for (art_id, uv_id, qte, prix, remise_pct, taux_tva) in lignes {
        let montant_brut = (*prix as f64 * qte).round() as i64;
        let remise_mt = (montant_brut as f64 * remise_pct / 100.0).round() as i64;
        let montant_ht = montant_brut - remise_mt;
        let montant_tva = (montant_ht as f64 * taux_tva).round() as i64;

        conn.execute(
            "INSERT INTO ligne_piece
             (id, piece_id, article_id, unite_vente_id, quantite,
              prix_unitaire, remise_pct, remise_montant,
              taux_tva, montant_tva, montant_ht, cree_le)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                piece_id, art_id, uv_id, qte, prix,
                remise_pct, remise_mt, taux_tva, montant_tva, montant_ht, now
            ],
        ).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// =====================================================================
//  Valider une facture → crée la vente (stock + caisse)
// =====================================================================

pub fn valider_facture(
    conn: &mut rusqlite::Connection,
    piece_id: String,
    mode_reglement: String,     // comptant | credit
    mode_paiement: Option<String>, // especes | orange_money | moov_money
    acompte: Option<i64>,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    valider_facture_sur(conn, piece_id, mode_reglement,
                        mode_paiement, acompte, utilisateur_role)
}

/// Logique de `valider_facture`, sur une connexion quelconque.
///
/// Separee de la commande pour etre jouable sur une base de test :
/// les scenarios de `tests_multi_depot` verifient ce que le SQL fait
/// reellement a la base, ce qu'aucun test de formule ne montre.
/// Conserve pour `tests_multi_depot`. Le corps a demenage dans
/// `noyau::argent`.
pub(crate) use crate::argent::valider_facture_sur;

// =====================================================================
//  Changer le statut d'une pièce
// =====================================================================

pub fn changer_statut_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
    nouveau_statut: String,
) -> Result<(), String> {
    let (type_piece, statut): (String, String) = conn
        .query_row(
            "SELECT type_piece, statut FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| "Pièce introuvable".to_string())?;
    // Emettre un bon, c'est constater que la marchandise bouge : il
    // nait entierement livre, dans la MEME transaction que le statut.
    let emet_un_bon = crate::coeur::pieces::changement_de_statut(&type_piece, &statut, &nouveau_statut)?;

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE piece_commerciale SET statut = ?1, modifie_le = ?2
         WHERE id = ?3",
        rusqlite::params![nouveau_statut, maintenant_iso(), piece_id],
    ).map_err(|e| e.to_string())?;
    if emet_un_bon {
        crate::livraisons::marquer_entierement_livre(&tx, &piece_id)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

// =====================================================================
//  Données complètes d'une pièce (pour impression)
// =====================================================================

/// La ligne imprimee d'un AVOIR ACCORDE (avoirs::accorder_avoir_client) :
/// sans marchandise, la piece n'a aucune `ligne_piece` et son document
/// sortirait a zero. Le montant vient de `avoir.montant`, le libelle de
/// la note — c'est une ligne d'affichage, rien n'est ecrit.
fn ligne_d_avoir_accorde(montant: i64, note: Option<&str>) -> serde_json::Value {
    let libelle = note
        .map(|n| n.rsplit_once(" — ").map(|(avant, _)| avant.to_string()).unwrap_or_else(|| n.to_string()))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Avoir accordé".to_string());
    serde_json::json!({
        "article_nom":    libelle,
        "unite_libelle":  "",
        "quantite":       1.0,
        "prix_unitaire":  montant,
        "remise_pct":     0.0,
        "remise_montant": 0,
        "taux_tva":       0.0,
        "montant_tva":    0,
        "montant_ht":     montant,
    })
}

pub fn lire_donnees_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
) -> Result<serde_json::Value, String> {

    // La pièce peut être côté client OU fournisseur (BCF/BRF/FAF/AVF) —
    // `JOIN client c ON c.id = pc.tiers_id` renvoyait ZERO ligne pour un
    // tiers fournisseur (l'id n'existe pas dans `client`), d'où l'erreur
    // "Query returned no rows" à l'impression de toute pièce fournisseur.
    // On lit d'abord la pièce seule, puis le tiers dans la bonne table.
    let (
        pc_id, type_piece, numero, statut, date_piece, date_echeance,
        remise_globale, note, tiers_type, tiers_id, auteur_nom,
    ): (String, String, String, String, String, Option<String>,
        f64, Option<String>, String, String, Option<String>) = conn.query_row(
        "SELECT pc.id, pc.type_piece, pc.numero, pc.statut,
                pc.date_piece, pc.date_echeance, pc.remise_globale, pc.note,
                pc.tiers_type, pc.tiers_id, u.nom
         FROM piece_commerciale pc
         LEFT JOIN utilisateur u ON u.id = pc.auteur_id
         WHERE pc.id = ?1",
        rusqlite::params![piece_id],
        |row| Ok((
            row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?,
            row.get(4)?, row.get(5)?, row.get::<_,f64>(6).unwrap_or(0.0),
            row.get(7)?, row.get(8)?, row.get(9)?, row.get(10)?,
        )),
    ).map_err(|_| "Pièce introuvable".to_string())?;

    // Tiers : `client` et `fournisseur` portent tous deux nom/telephone/
    // adresse/nif — seul `code` n'existe que côté client.
    let (tiers_nom, tiers_code, tiers_telephone, tiers_adresse, tiers_nif):
        (String, Option<String>, Option<String>, Option<String>, Option<String>) =
        if tiers_type == "client" {
            conn.query_row(
                // D35 : le nom (et le code, lot D.10) ecrits a l'emission,
                // s'ils ont ete figes.
                "SELECT COALESCE((SELECT tiers_nom FROM piece_commerciale WHERE id = ?2), nom),
                        COALESCE((SELECT tiers_code FROM piece_commerciale WHERE id = ?2), code),
                        telephone, adresse, nif FROM client WHERE id = ?1",
                rusqlite::params![tiers_id, piece_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            ).map_err(|_| "Client introuvable".to_string())?
        } else {
            conn.query_row(
                // Lot D.9 : le nom du fournisseur ecrit a l'emission.
                "SELECT COALESCE((SELECT tiers_nom FROM piece_commerciale WHERE id = ?2), nom),
                        NULL, telephone, adresse, nif FROM fournisseur WHERE id = ?1",
                rusqlite::params![tiers_id, piece_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            ).map_err(|_| "Fournisseur introuvable".to_string())?
        };
    // Une piece emise a un passant n'imprime ni telephone, ni adresse, ni
    // NIF : il n'en avait pas laisse (lot D.10 — la fiche a pu etre
    // promue ou rattachee depuis).
    let tiers_telephone = crate::passage::coordonnee_a_imprimer(&tiers_nom, tiers_telephone);
    let tiers_adresse = crate::passage::coordonnee_a_imprimer(&tiers_nom, tiers_adresse);
    let tiers_nif = crate::passage::coordonnee_a_imprimer(&tiers_nom, tiers_nif);

    // Clés conservées `client_*` pour ne pas casser le générateur HTML
    // frontend (genererPieceHTML/genererTicketThermique), qui ne
    // distingue pas encore client/fournisseur dans son template.
    // La reference du tiers, lue a part : ajouter une 12e colonne au
    // tuple ci-dessus obligerait a retoucher toutes ses lectures.
    let reference: Option<String> = conn
        .query_row(
            "SELECT reference FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| r.get(0),
        )
        .ok()
        .flatten();

    // D35 : ni « Client de passage » sur le papier, mais le code.
    let (tiers_nom, tiers_code) = crate::passage::tiers_a_imprimer(tiers_nom, tiers_code);
    let piece = serde_json::json!({
        "id":             pc_id,
        "type_piece":     type_piece,
        "numero":         numero,
        "reference":      reference,
        "statut":         statut,
        "date_piece":     date_piece,
        "date_echeance":  date_echeance,
        "remise_globale": remise_globale,
        "note":           note,
        "tiers_type":     tiers_type,
        "client_id":      tiers_id,
        "client_nom":     tiers_nom,
        "client_code":    tiers_code,
        "client_telephone": tiers_telephone,
        "client_adresse": tiers_adresse,
        "client_nif":     tiers_nif,
        "auteur_nom":     auteur_nom,
        // D58 : les colonnes gardees avec la piece, ou null (son genre).
        "colonnes":       crate::coeur::documents::colonnes_gardees(
            conn.query_row("SELECT colonnes FROM piece_commerciale WHERE id = ?1",
                rusqlite::params![piece_id], |r| r.get::<_, Option<String>>(0))
                .ok().flatten().as_deref()),
    });

    let mut stmt = conn.prepare(
        "SELECT a.nom, uv.libelle, lp.quantite, lp.prix_unitaire,
                lp.remise_pct, lp.remise_montant,
                lp.taux_tva, lp.montant_tva, lp.montant_ht, a.code_barre
         FROM ligne_piece lp
         JOIN article a ON a.id = lp.article_id
         JOIN unite_vente uv ON uv.id = lp.unite_vente_id
         WHERE lp.piece_id = ?1 ORDER BY lp.cree_le"
    ).map_err(|e| e.to_string())?;

    let mut lignes: Vec<serde_json::Value> = stmt.query_map(
        rusqlite::params![piece_id], |row| {
            let taux_tva: f64 = row.get(6)?;
            let montant_ht: i64 = row.get(8)?;
            // Recalculer montant_tva depuis taux si montant_tva = 0
            let montant_tva_raw: i64 = row.get(7)?;
            let montant_tva = if montant_tva_raw == 0 && taux_tva > 0.0 {
                // Filet de securite : TVA ajoutee au HT.
                (montant_ht as f64 * taux_tva).round() as i64
            } else {
                montant_tva_raw
            };
            Ok(serde_json::json!({
                "article_nom":    row.get::<_,String>(0)?,
                "unite_libelle":  row.get::<_,String>(1)?,
                "quantite":       row.get::<_,f64>(2)?,
                "prix_unitaire":  row.get::<_,i64>(3)?,
                "remise_pct":     row.get::<_,f64>(4)?,
                "remise_montant": row.get::<_,i64>(5)?,
                "taux_tva":       taux_tva,
                "montant_tva":    montant_tva,
                "montant_ht":     montant_ht,
                // A-2 : la « référence de l'article » que le réglage du
                // document peut afficher.
                "article_reference": row.get::<_,Option<String>>(9)?,
            }))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
    if lignes.is_empty() && piece["type_piece"] == "avoir_client" {
        let montant: i64 = conn
            .query_row(
                "SELECT montant FROM avoir WHERE piece_id = ?1",
                rusqlite::params![piece_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        lignes.push(ligne_d_avoir_accorde(montant, piece["note"].as_str()));
    }

    // Les totaux du papier, de la liste et de la creance ont UNE
    // definition : `coeur::pieces::totaux` (I2, H1).
    let remise_g = piece["remise_globale"].as_f64().unwrap_or(0.0);
    let t = totaux(&lignes_de_total(&lignes), remise_g);
    let vendu: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(lv.prix_pratique * lv.quantite), 0) AS INTEGER)
         FROM ligne_vente lv JOIN vente v ON v.id = lv.vente_id WHERE v.piece_id = ?1",
        rusqlite::params![piece_id], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    let total_ttc = total_du(t.ttc(), vendu);

    // Acompte : cherche via la vente liee (POS) OU via un paiement
    // direct sur la piece (valider_facture avec acompte) — cote CLIENT.
    // Cote FOURNISSEUR, le paiement est imputé directement sur la pièce
    // via paiement_fournisseur.piece_id (enregistrer_achat, D36/D38) —
    // jamais via `vente`, qui n'existe pas pour un achat.
    //
    // Tous les modes, avoir compris : la part reglee par un avoir ne se
    // doit plus. L'exclure imprimait cette part comme due.
    let total_paye: i64 = if tiers_type == "client" {
        conn.query_row(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS INTEGER)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1",
            rusqlite::params![piece_id], |r| r.get(0),
        ).unwrap_or(0)
    } else {
        conn.query_row(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
             FROM paiement_fournisseur WHERE piece_id = ?1",
            rusqlite::params![piece_id], |r| r.get(0),
        ).unwrap_or(0)
    };
    let reste_du = crate::coeur::calcul::reste_exigible(total_ttc, total_paye);
    // La part de `total_paye` qu'un retour a eteinte (paiement `mode =
    // 'retour'`) : elle fait le reste du, mais ce n'est pas un acompte —
    // le papier l'imprime sur sa propre ligne. Zero cote fournisseur.
    let eteint_par_retour: i64 = if tiers_type == "client" {
        conn.query_row(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS INTEGER)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1 AND p.mode = 'retour'",
            rusqlite::params![piece_id], |r| r.get(0),
        ).unwrap_or(0)
    } else {
        0
    };
    // La part reglee par un avoir : payee, mais pas un acompte verse.
    let regle_par_avoir: i64 = if tiers_type == "client" {
        conn.query_row(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS INTEGER)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1 AND p.mode = 'avoir'",
            rusqlite::params![piece_id], |r| r.get(0),
        ).unwrap_or(0)
    } else {
        0
    };

    let societe = conn.query_row(
        "SELECT nom, adresse, telephone, telephone2, email, nif, rccm,
                pied_facture, devise, site_web
         FROM parametres_societe WHERE id = 1",
        [], |row| Ok(serde_json::json!({
            "nom":        row.get::<_,String>(0)?,
            "adresse":    row.get::<_,Option<String>>(1)?,
            "telephone":  row.get::<_,Option<String>>(2)?,
            "telephone2": row.get::<_,Option<String>>(3)?,
            "email":      row.get::<_,Option<String>>(4)?,
            "nif":        row.get::<_,Option<String>>(5)?,
            "rccm":       row.get::<_,Option<String>>(6)?,
            "pied_facture": row.get::<_,Option<String>>(7)?,
            "devise":     row.get::<_,String>(8).unwrap_or("FCFA".to_string()),
            "site_web":   row.get::<_,Option<String>>(9)?,
        }))
    ).unwrap_or(serde_json::json!({"nom":"Ma Société","devise":"FCFA"}));

    Ok(serde_json::json!({
        "piece":   piece,
        "lignes":  lignes,
        "societe": societe,
        "totaux": {
            "total_ht":       t.ht,
            "total_tva":      t.tva,
            "remise_globale": remise_g,
            "remise_montant": t.remise,
            "total_net":      t.net,
            "total_ttc":      total_ttc,
            "par_taux":       recap_par_taux(&t),
            "total_paye":     total_paye,
            // « Acompte recu » = l'argent verse ; la dette eteinte par un
            // retour et la part reglee par avoir ont chacune leur ligne.
            "encaisse":       crate::coeur::calcul::acompte_verse(total_paye, eteint_par_retour, regle_par_avoir),
            "eteint_par_retour": eteint_par_retour,
            "regle_par_avoir": regle_par_avoir,
            "reste_du":       reste_du,
        }
    }))
}

// =====================================================================
//  Fiche client — résumé complet
// =====================================================================

pub fn lire_fiche_client(
    conn: &rusqlite::Connection,
    client_id: String,
) -> Result<serde_json::Value, String> {

    let client = conn.query_row(
        // `statut` (PLAN-EQUIPE H-2, D34) : meme forme que la version
        // serveur — une commande, deux versions, la meme reponse.
        // D50 (10-13) : l'etape du prospect, le depart du client.
        "SELECT id, code, nom, telephone, adresse, nif, email, cree_le, statut,
                etape_prospect, raison_sortie, parti_le
         FROM client WHERE id = ?1",
        rusqlite::params![client_id],
        |row| Ok(serde_json::json!({
            "id":        row.get::<_,String>(0)?,
            "code":      row.get::<_,String>(1)?,
            "nom":       row.get::<_,String>(2)?,
            "telephone": row.get::<_,Option<String>>(3)?,
            "adresse":   row.get::<_,Option<String>>(4)?,
            "nif":       row.get::<_,Option<String>>(5)?,
            "email":     row.get::<_,Option<String>>(6)?,
            "cree_le":   row.get::<_,String>(7)?,
            "statut":    row.get::<_,String>(8)?,
            "etape_prospect": row.get::<_,Option<String>>(9)?,
            "raison_sortie":  row.get::<_,Option<String>>(10)?,
            "parti_le":       row.get::<_,Option<String>>(11)?,
        }))
    ).map_err(|e| e.to_string())?;

    let (ca_total, nb_ventes): (i64, i64) = conn.query_row(
        "SELECT
            CAST(COALESCE(SUM(
              (SELECT COALESCE(SUM(prix_pratique * quantite), 0)
               FROM ligne_vente WHERE vente_id = v.id)
            ), 0) AS INTEGER),
            COUNT(*)
         FROM vente v WHERE v.client_id = ?1 AND v.statut != 'annulee'",
        rusqlite::params![client_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap_or((0, 0));
    // Net de ce que le client a rendu (coeur::calcul::ca_net) : sans
    // cela, un client qui rapporte tout passait pour un gros client.
    let retours: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(rt.montant_credit), 0) AS INTEGER)
         FROM retour rt JOIN vente v ON v.id = rt.vente_id
         WHERE v.client_id = ?1 AND v.statut != 'annulee'
           AND rt.mode_resolution <> ?2",
        rusqlite::params![client_id, crate::coeur::calcul::RETOUR_HORS_CA],
        |r| r.get(0),
    ).unwrap_or(0);
    let ca_total = crate::coeur::calcul::ca_net(ca_total, retours);

    // Ce qu'il doit : les creances que tous les ecrans lisent (I4).
    let encours = crate::creances::par_client(&crate::creances::ouvertes(conn)?).get(client_id.as_str()).copied().unwrap_or(0);

    let avoirs_total: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
         FROM avoir WHERE client_id = ?1 AND statut = 'ouvert'",
        rusqlite::params![client_id],
        |r| r.get(0),
    ).unwrap_or(0);

    let nb_pieces: i64 = conn.query_row(
        "SELECT COUNT(*) FROM piece_commerciale
         WHERE tiers_id = ?1 AND tiers_type = 'client'",
        rusqlite::params![client_id],
        |r| r.get(0),
    ).unwrap_or(0);

    let derniere_vente: Option<String> = conn.query_row(
        "SELECT date_vente FROM vente
         WHERE client_id = ?1 ORDER BY date_vente DESC LIMIT 1",
        rusqlite::params![client_id],
        |r| r.get(0),
    ).ok();

    Ok(serde_json::json!({
        "client": client,
        "stats": {
            "ca_total":       ca_total,
            "nb_ventes":      nb_ventes,
            "encours":        encours,
            "avoirs_total":   avoirs_total,
            "nb_pieces":      nb_pieces,
            "derniere_vente": derniere_vente,
        }
    }))
}

// =====================================================================
//  Proxy impression
// =====================================================================


// =====================================================================
//  Lire TOUTES les pièces fournisseur (page Pièces)
// =====================================================================

pub fn lire_toutes_pieces_fournisseur(
    conn: &rusqlite::Connection,
    type_filtre: Option<String>,
    statut: Option<String>,
    recherche: Option<String>,
    fournisseur_id: Option<String>,
    date_debut: Option<String>,
    date_fin: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {

    let mut conditions = vec!["pc.tiers_type = 'fournisseur'".to_string()];
    let mut valeurs: Vec<String> = Vec::new();
    let mut lier = |conditions: &mut Vec<String>, gabarit: &str, v: String| {
        valeurs.push(v);
        conditions.push(gabarit.replace("?n", &format!("?{}", valeurs.len())));
    };
    // Les bornes de date, comme cote client : la liste fournisseur ne
    // les avait pas, et « les receptions de la semaine » se cherchaient
    // a l'oeil.
    if let Some(dd) = date_debut.as_ref().filter(|d| !d.is_empty()) {
        lier(&mut conditions, "pc.date_piece >= ?n", dd.clone());
    }
    if let Some(df) = date_fin.as_ref().filter(|d| !d.is_empty()) {
        lier(&mut conditions, "pc.date_piece <= ?n", df.clone());
    }

    if let Some(ref tf) = type_filtre {
        lier(&mut conditions, "pc.type_piece = ?n", tf.clone());
    }
    if let Some(ref s) = statut {
        lier(&mut conditions, "pc.statut = ?n", s.clone());
    }
    if let Some(ref r) = recherche {
        // Lot D.9 : le nom d'aujourd'hui comme celui ecrit sur la piece.
        lier(&mut conditions,
            "(pc.numero LIKE ?n OR f.nom LIKE ?n \
              OR COALESCE(pc.tiers_nom, '') LIKE ?n \
              OR COALESCE(pc.reference, '') LIKE ?n)",
            format!("%{r}%"));
    }
    if let Some(ref fid) = fournisseur_id {
        lier(&mut conditions, "pc.tiers_id = ?n", fid.clone());
    }

    let where_clause = conditions.join(" AND ");

    let sql = format!(
        "SELECT pc.id, pc.type_piece, pc.numero, pc.statut,
                pc.date_piece, pc.date_echeance, pc.remise_globale, pc.note,
                -- Lot D.9 : une piece emise garde le nom du fournisseur
                -- ecrit a son emission (fige au renommage).
                f.id as tiers_id, COALESCE(pc.tiers_nom, f.nom) as tiers_nom,
                COALESCE(f.telephone, '') as tiers_code,
                CAST(COALESCE(
                  (SELECT SUM(lp.montant_ht) FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0
                ) AS INTEGER) as total_ht,
                CAST(COALESCE(
                  (SELECT SUM(lp.montant_tva) FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0
                ) AS INTEGER) as total_tva,
                -- Encaisse : via la vente liee (client) ou via les
                -- paiements imputes a la piece (fournisseur).
                CAST(COALESCE(
                  (SELECT SUM(pa.montant) FROM paiement pa
                   JOIN vente ve ON ve.id = pa.vente_id
                   WHERE ve.piece_id = pc.id)
                  , 0) + COALESCE(
                  (SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                   WHERE pf.piece_id = pc.id)
                  , 0) AS INTEGER) as total_paye,
                u.nom as auteur_nom,
                pc.piece_origine_id,
                -- Axe livraison. Cote fournisseur il dit ce qui est
                -- deja RECU sur une commande, meme lecture.
                COALESCE((SELECT SUM(lp.quantite_livree)
                          FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0),
                COALESCE((SELECT SUM(lp.quantite)
                          FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0),
                -- 19 : la reference du tiers (le numero du fournisseur sur
                -- SA facture). Ajoutee EN DERNIER : les indices 0..18 que
                -- les quatre lectures attendent ne bougent pas.
                pc.reference
         FROM piece_commerciale pc
         JOIN fournisseur f ON f.id = pc.tiers_id
         LEFT JOIN utilisateur u ON u.id = pc.auteur_id
         WHERE {}
         ORDER BY pc.date_piece DESC, pc.cree_le DESC",
        where_clause
    );

    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;

    let remisees = lignes_remisees(conn, "fournisseur")?;
    let x = stmt.query_map(rusqlite::params_from_iter(valeurs.iter()), |row| {
        let total_ht: i64 = row.get(11)?;
        let total_paye: i64 = row.get(13)?;
        let remise_g: f64 = row.get(6).unwrap_or(0.0);
        let TotauxListe { net: total_net, tva: total_tva, remise: remise_mt, ttc: total_ttc_calc } =
            totaux_de_liste(total_ht, row.get(12)?, remisees.get(&row.get::<_, String>(0)?), remise_g, 0);
        let type_piece: String = row.get(1)?;
        let statut: String = row.get(3)?;
        // Un AVF n'est jamais un impaye : c'est un credit, ou rien s'il
        // a ete rembourse en especes (coeur).
        let reste = if type_piece == "avoir_fournisseur" {
            crate::coeur::calcul::credit_avoir_fournisseur(&statut, total_ttc_calc)
        } else {
            crate::coeur::calcul::reste_exigible(total_ttc_calc, total_paye)
        };
        Ok(serde_json::json!({
            "id":               row.get::<_,String>(0)?,
            "type_piece":       type_piece,
            "numero":           row.get::<_,String>(2)?,
            "statut":           statut,
            "date_piece":       row.get::<_,String>(4)?,
            "date_echeance":    row.get::<_,Option<String>>(5)?,
            "remise_globale":   remise_g,
            "note":             row.get::<_,Option<String>>(7)?,
            "tiers_id":         row.get::<_,String>(8)?,
            "tiers_nom":        row.get::<_,String>(9)?,
            "tiers_code":       row.get::<_,String>(10)?,
            "total_ht":         total_ht,
            "total_tva":        total_tva,
            "remise_montant":   remise_mt,
            "total_net":        total_net,
            "total_ttc":        total_ttc_calc,
            "total_paye":       total_paye,
            "reste":            reste,
            // Index decales de 1 : total_paye s'est insere en 13.
            "auteur_nom":       row.get::<_,Option<String>>(14)?,
            "piece_origine_id": row.get::<_,Option<String>>(15)?,
            // Pas de credit_ouvert ici : les index ne sont pas ceux de
            // la requete client, ou il occupe le 16.
            "etat_livraison":   crate::livraisons::etat(
                                  row.get::<_,f64>(16).unwrap_or(0.0),
                                  row.get::<_,f64>(17).unwrap_or(0.0)),
            // 18 ici, 19 cote client : pas de credit_ouvert dans cette
            // requete. Voir le commentaire juste au-dessus.
            "reference":        row.get::<_,Option<String>>(18)?,
        }))
    }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
    Ok(x)
}

// =====================================================================
//  Créer une pièce fournisseur
// =====================================================================

#[allow(clippy::too_many_arguments)]
pub fn creer_piece_fournisseur(
    conn: &rusqlite::Connection,
    fournisseur_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    verifier_lignes_piece(&lignes)?;
    // Le « Fournisseur divers » n'a que les FAF payees de ses achats :
    // une piece a la main (BCF, BRF, FAF a credit) rouvrirait la dette
    // envers personne.
    crate::coeur::tiers::refuser_si_fournisseur_divers(
        crate::achats::est_fournisseur_divers(conn, &fournisseur_id),
        "une pièce saisie à la main",
    )?;
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);
    let now = crate::utils::maintenant_iso();
    let (date_piece, _) = crate::argent::date_de_la_piece(&now, date_piece.as_deref())?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let numero = reserver_numero(&conn, &type_piece)?;
    let remise_g = remise_globale.unwrap_or(0.0);

    let statut = match type_piece.as_str() {
        // BRF et FAF naissent en BROUILLON : les prix du bon de commande
        // sont indicatifs, ceux facturés par le fournisseur different
        // presque toujours. Le brouillon permet de les corriger avant
        // que la piece ne soit figee (coeur::pieces).
        "bon_commande_fournisseur" => "emis",
        "bon_reception"            => "brouillon",
        "facture_fournisseur"      => "brouillon",
        "avoir_fournisseur"        => "emis",
        _                          => "brouillon",
    };

    conn.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,?2,?3,?4,'fournisseur',?5,?6,?7,?8,?9,?10,?11,?12,?13,'app')",
        rusqlite::params![
            piece_id, type_piece, numero, statut,
            fournisseur_id, piece_origine_id, auteur,
            date_piece, date_echeance, remise_g, note, now, now
        ],
    ).map_err(|e| e.to_string())?;

    inserer_lignes(&conn, &piece_id, &lignes, &now)?;

    Ok(serde_json::json!({
        "id": piece_id, "numero": numero, "statut": statut,
    }))
}
// Patch à ajouter à la fin de pieces.rs

// =====================================================================
//  Modifier une pièce (seulement si statut != validee/transfere/annule)
// =====================================================================

/// `date_piece` : la date de l'AFFAIRE, pas celle de la saisie.
///
/// Une boutique note sur papier et saisit le soir, parfois le samedi
/// pour la semaine — une coupure de courant suffit. Imposer la date du
/// jour ferait tomber la vente dans le mauvais mois, et le rapport ne
/// vaudrait plus rien. `None` garde la date en place.
///
/// Ce qui ne bouge PAS avec elle : le mouvement de caisse. L'argent est
/// entre dans le tiroir quand il y est entre, et c'est ce que le
/// comptage du soir verifie.
pub fn modifier_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
    note: Option<String>,
    date_echeance: Option<String>,
    remise_globale: Option<f64>,
    lignes: Option<Vec<LignePieceInput>>,
    date_piece: Option<String>,
) -> Result<(), String> {
    if let Some(ls) = lignes.as_deref() { verifier_lignes_piece(ls)?; }

    // Immuabilite : voir coeur::pieces. Une piece engageante (facture,
    // avoir) est figee des son emission, pas seulement une fois validee.
    let (statut, type_piece): (String, String) = conn.query_row(
        "SELECT statut, type_piece FROM piece_commerciale WHERE id = ?1",
        rusqlite::params![piece_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).map_err(|_| "Pièce introuvable".to_string())?;

    crate::coeur::pieces::peut_modifier(&type_piece, &statut)?;

    // Une date saisie passe par la regle pure : pas de futur, pas de
    // recul au-dela de la fenetre. QUI a le droit d'antidater est une
    // permission, verifiee par le serveur — pas ici.
    let date_piece = date_piece.filter(|d| !d.trim().is_empty());
    if let Some(d) = date_piece.as_deref() {
        crate::coeur::dates::verifier_date_saisie_maintenant(d)?;
    }

    let now = maintenant_iso();

    // Mettre à jour les champs
    conn.execute(
        "UPDATE piece_commerciale
         SET note = ?1, date_echeance = ?2,
             remise_globale = COALESCE(?3, remise_globale),
             date_piece = COALESCE(?6, date_piece),
             modifie_le = ?4
         WHERE id = ?5",
        rusqlite::params![note, date_echeance, remise_globale, now, piece_id, date_piece],
    ).map_err(|e| e.to_string())?;

    // Si nouvelles lignes fournies → remplacer
    if let Some(nouvelles_lignes) = lignes {
        conn.execute(
            "DELETE FROM ligne_piece WHERE piece_id = ?1",
            rusqlite::params![piece_id],
        ).map_err(|e| e.to_string())?;
        inserer_lignes(&conn, &piece_id, &nouvelles_lignes, &now)?;
    }

    Ok(())
}

// =====================================================================
//  Annuler une pièce
// =====================================================================

/// La piece annulee venait d'une autre, qui n'a plus de descendant : elle
/// redevient « emise », facturable et annulable (B3). Voir
/// `coeur::pieces::source_a_rouvrir`.
fn rouvrir_la_source(conn: &rusqlite::Connection, piece_id: &str, now: &str) -> Result<(), String> {
    use rusqlite::OptionalExtension;
    let source: Option<(String, String)> = conn.query_row(
        "SELECT s.id, s.statut FROM piece_commerciale p
         JOIN piece_commerciale s ON s.id = p.piece_origine_id WHERE p.id = ?1",
        rusqlite::params![piece_id], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional().map_err(|e| e.to_string())?;
    let Some((source_id, statut)) = source else { return Ok(()) };
    let autre: i64 = conn.query_row(
        "SELECT COUNT(*) FROM piece_commerciale
         WHERE piece_origine_id = ?1 AND statut <> 'annule'
           AND type_piece NOT IN ('avoir_client','avoir_fournisseur')",
        rusqlite::params![source_id], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if crate::coeur::pieces::source_a_rouvrir(&statut, autre > 0) {
        conn.execute(
            "UPDATE piece_commerciale SET statut = 'emis', modifie_le = ?1 WHERE id = ?2",
            rusqlite::params![now, source_id],
        ).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn annuler_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
    motif: Option<String>,
) -> Result<(), String> {

    let (statut, type_piece): (String, String) = conn.query_row(
        "SELECT statut, type_piece FROM piece_commerciale WHERE id = ?1",
        rusqlite::params![piece_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).map_err(|_| "Pièce introuvable".to_string())?;

    // Une piece qui a produit des ecritures ne s'annule pas : la
    // correction passe par un avoir, sinon on laisse des paiements ou
    // des mouvements de stock orphelins.
    let a_produit_effets: bool = conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM vente WHERE piece_id = ?1
             UNION ALL
             SELECT 1 FROM paiement_fournisseur WHERE piece_id = ?1
             UNION ALL
             SELECT 1 FROM piece_commerciale WHERE piece_origine_id = ?1
                AND statut <> 'annule'
         )",
        rusqlite::params![piece_id],
        |r| r.get::<_, i64>(0),
    ).unwrap_or(0) != 0;

    crate::coeur::pieces::peut_annuler(&type_piece, &statut, a_produit_effets)?;
    let stock_bouge = conn.query_row(
        "SELECT COUNT(*) FROM mouvement_stock WHERE operation_id = ?1",
        rusqlite::params![piece_id], |r| r.get::<_, i64>(0),
    ).map_err(|e| e.to_string())? > 0;
    crate::coeur::pieces::refuser_si_stock_bouge(&type_piece, stock_bouge)?;

    // Un AVC porte un CREDIT dans la table `avoir` (D44), qui n'est ni
    // une vente, ni un paiement, ni une piece derivee : le controle
    // ci-dessus ne le voyait pas. Annuler la piece laissait donc le
    // credit ouvert — le client gardait son avoir alors que le document
    // qui le justifie venait d'etre annule.
    //
    // On refuse plutot que de fermer le credit d'office : effacer en
    // silence de l'argent du client est pire que le lui laisser.
    let credit_ouvert: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER) FROM avoir
         WHERE piece_id = ?1 AND statut = 'ouvert'",
        rusqlite::params![piece_id], |r| r.get(0),
    ).unwrap_or(0);

    if credit_ouvert > 0 {
        return Err(format!(
            "Cet avoir porte encore {} F de crédit non consommé. \
             Le rembourser au client, ou attendre qu'il l'utilise, \
             avant d'annuler la pièce.",
            credit_ouvert
        ));
    }

    let now = maintenant_iso();
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);

    // Acompte deja encaisse -> sortie de caisse pour equilibre du tiroir.
    let acompte: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(p.montant),0) AS INTEGER)
         FROM paiement p
         JOIN vente v ON v.id = p.vente_id
         WHERE v.piece_id = ?1 AND p.mode <> 'avoir'",
        rusqlite::params![piece_id], |r| r.get(0),
    ).unwrap_or(0);
    if acompte > 0 {
        // Acompte rendu au client : sortie reelle du tiroir.
        let sid = crate::utils::exiger_session_caisse(&conn)?;
        {
            conn.execute(
                "INSERT INTO mouvement_caisse
                 (id, session_id, sens, moyen, montant, motif, libelle,
                  date_mouvement, cree_le, cree_par, origine)
                 VALUES (?1,?2,'sortie','especes',?3,'remboursement',
                         'Annulation — acompte rendu',?4,?5,?6,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), sid, acompte, now, now, auteur
                ],
            ).ok();
        }
    }

    // Un bon emis avait fait bouger le stock : l'annuler le ramene.
    // Sinon la marchandise resterait sortie au nom d'un document qui
    // n'existe plus.
    if crate::coeur::pieces::constate_le_stock(&type_piece) {
        crate::livraisons::marquer_rien_livre(conn, &piece_id)?;
    }

    conn.execute(
        "UPDATE piece_commerciale
         SET statut = 'annule', note = COALESCE(?1, note), modifie_le = ?2
         WHERE id = ?3",
        rusqlite::params![motif, now, piece_id],
    ).map_err(|e| e.to_string())?;
    rouvrir_la_source(conn, &piece_id, &now)?;

    // Journaliser
    conn.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'piece_annulee','piece_commerciale',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            piece_id, auteur,
            format!(r#"{{"type":"{}","motif":"{}"}}"#,
                type_piece,
                motif.as_deref().unwrap_or("")),
            now
        ],
    ).ok();

    Ok(())
}

// =====================================================================
//  Dupliquer une pièce (créer une copie en brouillon)
// =====================================================================

pub fn dupliquer_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
) -> Result<serde_json::Value, String> {

    let (client_id, type_piece, remise_g, date_ech, note, depot_src): 
        (String, String, f64, Option<String>, Option<String>, Option<String>) =
        conn.query_row(
            "SELECT tiers_id, type_piece, remise_globale, date_echeance, note,
                    depot_id
             FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,
                    r.get(5)?)),
        ).map_err(|_| "Pièce introuvable".to_string())?;

    // La copie est etablie dans le meme magasin que l'originale.
    let depot = depot_de_piece(&conn, depot_src);

    let lignes = lire_lignes_raw(&conn, &piece_id)?;
    let now = maintenant_iso();
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);
    let nouvelle_id = uuid::Uuid::new_v4().to_string();
    let numero = reserver_numero(&conn, &type_piece)?;

    // `piece_origine_id` reste NULL : une copie n'est pas une pièce
    // ISSUE de l'originale, c'est une seconde pièce indépendante. La
    // renseigner faisait passer la copie pour un transfert — le garde-fou
    // anti-doublon aurait alors bloqué la conversion de l'original, et la
    // liste affichait la flèche « issue de » sur un simple duplicata. Le
    // lien reste tracé dans le journal, qui est fait pour ça (invariant 11).
    conn.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,?2,?3,'brouillon',
         CASE WHEN ?2 IN ('bon_commande_fournisseur','bon_reception',
                          'facture_fournisseur','avoir_fournisseur')
              THEN 'fournisseur' ELSE 'client' END,
         ?4,?12,?5,?6,?7,?8,?9,?10,?11,'app')",
        rusqlite::params![
            nouvelle_id, type_piece, numero,
            client_id, auteur,
            now, date_ech, remise_g,
            note.map(|n| format!("[Copie] {}", n)).or(Some("[Copie]".to_string())),
            now, now, depot
        ],
    ).map_err(|e| e.to_string())?;

    inserer_lignes_raw(&conn, &nouvelle_id, &lignes, &now)?;
    recopier_colonnes(&conn, &piece_id, &nouvelle_id)?;

    conn.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'piece_dupliquee','piece_commerciale',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            nouvelle_id, auteur,
            format!(r#"{{"copie_de":"{}","numero":"{}"}}"#, piece_id, numero),
            now
        ],
    ).ok();

    Ok(serde_json::json!({
        "id": nouvelle_id, "numero": numero, "statut": "brouillon"
    }))
}

/// Retourne l'id de la piece commerciale liee a une vente.
///
/// Permet a l'impression POS de lire la MEME source que l'ecran Pieces
/// (lire_donnees_piece), au lieu de lire_donnees_facture. Un seul jeu de
/// donnees, donc un seul generateur HTML a maintenir.
pub fn lire_piece_de_vente(
    conn: &rusqlite::Connection,
    vente_id: String,
) -> Result<Option<String>, String> {
    let piece_id: Option<String> = conn.query_row(
        "SELECT piece_id FROM vente WHERE id = ?1",
        rusqlite::params![vente_id],
        |r| r.get(0),
    ).map_err(|_| "Vente introuvable".to_string())?;
    Ok(piece_id)
}

/// Annule une facture client PAR AVOIR — la seule annulation possible
/// une fois que la facture a produit ses effets.
///
/// Pourquoi pas une suppression : la facture porte un numero dans une
/// serie sequentielle et a genere une vente, une sortie de stock et
/// parfois un encaissement. L'effacer laisserait un trou dans la serie
/// et des ecritures orphelines. La contrepartie est un avoir AVC, qui
/// documente l'annulation au lieu de la masquer.
///
/// Ce que la commande defait reellement :
///   - le stock est reintegre (mouvement 'retour')
///   - la vente passe en 'annulee' et sort des creances
///   - l'acompte deja encaisse est SOIT rembourse en caisse,
///     SOIT transforme en avoir client utilisable plus tard
///   - un AVC est cree, lie a la facture d'origine
pub fn annuler_facture_par_avoir(
    conn: &mut rusqlite::Connection,
    piece_id: String,
    // "especes" -> remboursement immediat | "avoir" -> credit client
    mode_remboursement: Option<String>,
    // Moyen si remboursement : especes | orange_money | moov_money
    moyen: Option<String>,
    motif: Option<String>,
) -> Result<serde_json::Value, String> {
    annuler_facture_par_avoir_sur(conn, piece_id, mode_remboursement,
                                  moyen, motif)
}

/// Logique de `annuler_facture_par_avoir`, sur une connexion quelconque.
///
/// Separee de la commande pour etre jouable sur une base de test :
/// les scenarios de `tests_multi_depot` verifient ce que le SQL fait
/// reellement a la base, ce qu'aucun test de formule ne montre.
pub fn annuler_facture_par_avoir_sur(
    conn: &mut rusqlite::Connection,
    piece_id: String,
    mode_remboursement: Option<String>,
    moyen: Option<String>,
    motif: Option<String>,
) -> Result<serde_json::Value, String> {
    let (type_piece, statut, client_id, numero_src): (String, String, String, String) =
        conn.query_row(
            "SELECT type_piece, statut, tiers_id, numero
             FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ).map_err(|_| "Pièce introuvable".to_string())?;

    if type_piece != "facture" {
        return Err("Seule une facture client s'annule par avoir".to_string());
    }
    if statut == "annule" {
        return Err("Facture déjà annulée".to_string());
    }

    // Vente liee — c'est elle qui porte les effets.
    let vente: Option<(String, String)> = conn.query_row(
        "SELECT id, depot_id FROM vente WHERE piece_id = ?1",
        rusqlite::params![piece_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).ok();

    let now = maintenant_iso();
    let auteur = crate::argent::id_utilisateur_courant_pub(&conn);
    let rembourse = mode_remboursement.as_deref() != Some("avoir");

    let tx = conn.transaction().map_err(|e| e.to_string())?;

    // Reserve DANS la transaction : si l'enregistrement echoue plus
    // bas, le retour arriere annule aussi l'increment, et la serie
    // n'a pas de trou.
    let numero_avoir = reserver_numero(&tx, "avoir_client")?;
    let avoir_piece_id = uuid::Uuid::new_v4().to_string();
    let mut total_avoir: i64 = 0;
    // Ce qui revient au client, en argent et en avoir.
    let (mut en_argent, mut en_avoir): (i64, i64) = (0, 0);

    // ---- 1. Piece AVC, copie des lignes de la facture ----
    tx.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          piece_origine_id, auteur_id, date_piece, remise_globale, note,
          cree_le, modifie_le, origine)
         VALUES (?1,'avoir_client',?2,?3,'client',?4,?5,?6,?7,0.0,?8,?9,?10,'annulation')",
        rusqlite::params![
            avoir_piece_id, numero_avoir,
            // Toujours 'paye' : une AVC d'annulation est close des son
            // emission. Elle vaut le total de la FACTURE, alors que le
            // credit eventuel ne porte que sur l'acompte — les lier
            // afficherait un « reste » qui ne veut rien dire. Le credit
            // vit dans `avoir`, sans `piece_id` (bug #8).
            // 'emis' la rendait aussi modifiable, ce qu'un document
            // d'annulation ne doit jamais etre (invariant 4).
            "paye",
            client_id, piece_id, auteur, now,
            motif.clone().unwrap_or_else(|| format!("Annulation de {}", numero_src)),
            now, now
        ],
    ).map_err(|e| e.to_string())?;

    let lignes = lire_lignes_raw(&tx, &piece_id)?;
    inserer_lignes_raw(&tx, &avoir_piece_id, &lignes, &now)?;
    recopier_colonnes(&tx, &piece_id, &avoir_piece_id)?;

    // ---- 2. Defaire les effets de la vente ----
    if let Some((vente_id, depot_id)) = vente {
        total_avoir = tx.query_row(
            "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS INTEGER)
             FROM ligne_vente WHERE vente_id = ?1",
            rusqlite::params![vente_id], |r| r.get(0),
        ).unwrap_or(0);

        // Lu AVANT de remettre le stock : ce qui revient vaut ce que les
        // retours n'ont pas deja ramene, et ne se rend qu'une fois (B11).
        let argent = crate::retours::versements(&tx, &vente_id)?;
        let mut credit: i64 = 0;

        // Reintegration du stock, ligne par ligne.
        //
        // Le depot est celui de la LIGNE, pas l'en-tete de la vente :
        // une vente repartie sortait la marchandise de deux magasins et
        // la rendait entierement au premier — deux stocks faux d'un
        // coup. `depot_source_id` est non nul, le COALESCE ne couvre
        // que les bases anciennes.
        let mut st = tx.prepare(
            "SELECT lv.id, lv.article_id, lv.quantite, COALESCE(u.facteur, 1.0),
                    COALESCE(lv.depot_source_id, ?2), lv.prix_pratique
             FROM ligne_vente lv
             LEFT JOIN unite_vente u ON u.id = lv.unite_vente_id
             WHERE lv.vente_id = ?1"
        ).map_err(|e| e.to_string())?;
        let l: Vec<(String, String, f64, f64, String, i64)> = st.query_map(
            rusqlite::params![vente_id, depot_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
        drop(st);

        for (ligne_id, art, qte, facteur, depot_ligne, prix) in l {
            // Ce qui est deja revenu par un retour ne revient pas une
            // seconde fois : sans cela, annuler une facture dont une
            // ligne avait ete retournee creditait le stock deux fois.
            let deja: f64 = tx.query_row(
                "SELECT COALESCE(SUM(quantite), 0) FROM retour
                 WHERE vente_id = ?1
                   AND (ligne_vente_id = ?2
                        OR (ligne_vente_id IS NULL AND article_id = ?3))",
                rusqlite::params![vente_id, ligne_id, art], |r| r.get(0),
            ).unwrap_or(0.0);

            credit += (prix as f64 * (qte - deja).max(0.0)).round() as i64;
            let base = (qte - deja).max(0.0) * facteur;
            if base <= 0.0 { continue; }

            // Le stock suit desormais son mouvement : le declencheur
            // `stock_suit_les_mouvements` met le compteur a jour dans la meme
            // transaction. L'ecrire ici le compterait deux fois.

            tx.execute(
                "INSERT INTO mouvement_stock
                 (id, article_id, depot_id, type_mouvement, quantite_delta,
                  operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine)
                 VALUES (?1,?2,?3,'retour',?4,?5,?6,?7,?8,?9,'annulation')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), art, depot_ligne, base,
                    avoir_piece_id, auteur, now, now, auteur
                ],
            ).map_err(|e| e.to_string())?;
        }

        tx.execute(
            "UPDATE vente SET statut = 'annulee', modifie_le = ?1 WHERE id = ?2",
            rusqlite::params![now, vente_id],
        ).map_err(|e| e.to_string())?;

        // ---- 3. Ce que le client a verse lui revient : l'argent en
        // argent (ou en avoir s'il prefere), l'avoir en avoir (D15).
        let (especes, avoir) = argent.rendre(credit);
        (en_argent, en_avoir) = if rembourse { (especes, avoir) } else { (0, especes + avoir) };
        {
            if en_argent > 0 {
                let m = moyen.as_deref().unwrap_or("especes");
                let session: Option<String> = tx.query_row(
                    "SELECT id FROM session_caisse WHERE statut = 'ouverte' LIMIT 1",
                    [], |r| r.get(0),
                ).ok();
                if let Some(sid) = session {
                    tx.execute(
                        "INSERT INTO mouvement_caisse
                         (id, session_id, sens, moyen, montant, motif, libelle,
                          operation_id, date_mouvement, cree_le, cree_par, origine)
                         VALUES (?1,?2,'sortie',?3,?4,'remboursement',?5,?6,?7,?8,?9,'app')",
                        rusqlite::params![
                            uuid::Uuid::new_v4().to_string(), sid, m, en_argent,
                            format!("Annulation {}", numero_src),
                            avoir_piece_id, now, now, auteur
                        ],
                    ).map_err(|e| e.to_string())?;
                } else {
                    return Err(
                        "Aucune session de caisse ouverte — impossible de                          rembourser l'acompte. Ouvrir la caisse, ou choisir                          un avoir client.".to_string()
                    );
                }
            }
            if en_avoir > 0 {
                // Credit conserve : le client l'utilisera sur une prochaine vente.
                tx.execute(
                    "INSERT INTO avoir
                     (id, client_id, montant, statut, cree_le, origine)
                     VALUES (?1,?2,?3,'ouvert',?4,'annulation')",
                    rusqlite::params![
                        uuid::Uuid::new_v4().to_string(), client_id, en_avoir, now
                    ],
                ).map_err(|e| e.to_string())?;
            }
        }
    }

    let acompte = en_argent + en_avoir;

    // ---- 4. Marquer la facture ----
    tx.execute(
        "UPDATE piece_commerciale
         SET statut = 'annule',
             note = ?1,
             modifie_le = ?2
         WHERE id = ?3",
        rusqlite::params![
            format!("Annulée par avoir {}", numero_avoir), now, piece_id
        ],
    ).map_err(|e| e.to_string())?;

    tx.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'facture_annulee_par_avoir','piece_commerciale',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(), piece_id, auteur,
            format!(r#"{{"avoir":"{}","acompte":{},"rembourse":{}}}"#,
                    numero_avoir, acompte, rembourse),
            now
        ],
    ).ok();

    tx.commit().map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "numero_avoir": numero_avoir,
        "piece_id":     avoir_piece_id,
        "total":        total_avoir,
        "acompte":      acompte,
        "rembourse":    rembourse,
    }))
}

/// Vente liee a une piece — inverse de lire_piece_de_vente.
///
/// Permet d'encaisser directement depuis l'ecran Pieces : la creance
/// est portee par la vente, pas par la piece.
pub fn lire_vente_de_piece(
    conn: &rusqlite::Connection,
    piece_id: String,
) -> Result<Option<String>, String> {
    let vente_id: Option<String> = conn.query_row(
        "SELECT id FROM vente WHERE piece_id = ?1 LIMIT 1",
        rusqlite::params![piece_id],
        |r| r.get(0),
    ).ok();
    Ok(vente_id)
}
// =====================================================================
//  LES PIECES, SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================
//
// Les vingt-et-une commandes de ce module, portees sur `Base`. Le texte
// suit les versions `Connection` pas a pas — memes refus, memes
// messages, meme ordre d'ecriture — avec les ecarts systematiques du
// portage :
//
// - chaque table cloisonnee porte son `dossier_id`, lu une fois avant
//   la transaction ;
// - les listes filtrent par PARAMETRES LIES, plus par interpolation :
//   `format!("pc.statut = '{}'")` avec un `replace('\'', "''")` tient
//   tant que personne n'invente un autre caractere a echapper. Un
//   parametre lie n'a rien a echapper ;
// - `LOWER(x) LIKE LOWER('%' || ?n || '%')` : LIKE ignore la casse sur
//   SQLite, pas sur PostgreSQL. Ecrit une fois pour les deux ;
// - `date('now')` devient un parametre calcule ici ;
// - les sommes sont enveloppees dans `CAST(... AS BIGINT)` ;
// - ce qui ecrit plusieurs lignes le fait DANS une transaction, meme la
//   ou la version SQLite ne le faisait pas (`creer_piece`,
//   `modifier_piece`, `dupliquer_piece`) : une piece sans ses lignes,
//   ou un avoir sans sa piece, sont exactement les demi-ecritures
//   qu'une transaction existe pour interdire.
//
// Les aides — depot, descendant, lignes — prennent un `impl Acces` :
// elles servent aussi bien hors transaction que dedans, sans copie.

use crate::argent::{id_utilisateur_courant_sur, lire_lignes_raw_sur, reserver_numero_sur};
use crate::base::{Acces, Base};
use crate::parametres;

/// Statut de naissance d'une piece, selon son type. Un seul endroit
/// pour les deux chemins (creation, conversion) : la version SQLite en
/// avait deux tables qui pouvaient diverger.
fn statut_initial(type_piece: &str, par_conversion: bool) -> &'static str {
    match type_piece {
        "avoir_client" | "avoir_fournisseur" => "emis",
        // Par conversion d'une commande, le BL nait emis ET livre : la
        // marchandise part avec lui. Cree a la main, il se prepare en
        // brouillon et ne sort rien avant d'etre emis.
        "bon_livraison" if par_conversion => "emis",
        // A la creation directe, un BCF nait emis ; par conversion il
        // n'arrive jamais ici (rien ne se convertit EN bon de commande).
        "bon_commande_fournisseur" if !par_conversion => "emis",
        _ => "brouillon",
    }
}

fn tiers_type_de(type_piece: &str) -> &'static str {
    match type_piece {
        "bon_commande_fournisseur" | "bon_reception" | "facture_fournisseur"
        | "avoir_fournisseur" => "fournisseur",
        _ => "client",
    }
}

/// Depot a inscrire sur une piece : celui demande s'il est actif, sinon
/// le defaut du dossier. `depot` est cloisonnee.
pub fn depot_de_piece_sur(acces: &mut impl Acces, demande: Option<String>) -> Option<String> {
    let dossier = acces.dossier().to_string();
    if let Some(d) = demande.filter(|d| !d.is_empty()) {
        let existe = acces
            .lire_une(
                "SELECT id FROM depot WHERE id = ?1 AND actif = 1 AND dossier_id = ?2",
                &parametres![d, dossier.clone()],
                |r| r.get::<String>(0),
            )
            .ok()
            .flatten();
        if existe.is_some() {
            return existe;
        }
    }
    acces
        .lire_une(
            "SELECT id FROM depot WHERE est_defaut = 1 AND actif = 1 AND dossier_id = ?1 LIMIT 1",
            &parametres![dossier],
            |r| r.get::<String>(0),
        )
        .ok()
        .flatten()
}

/// Numero d'une piece deja issue de `piece_id` — le second verrou
/// anti-doublon (voir `descendant_actif`).
pub fn descendant_actif_sur(acces: &mut impl Acces, piece_id: &str) -> Option<String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT numero FROM piece_commerciale
             WHERE piece_origine_id = ?1
               AND statut <> 'annule'
               AND type_piece NOT IN ('avoir_client','avoir_fournisseur')
               AND dossier_id = ?2
             ORDER BY cree_le LIMIT 1",
            &parametres![piece_id, dossier],
            |r| r.get::<String>(0),
        )
        .ok()
        .flatten()
}

/// Ecrit les lignes d'une piece depuis la saisie (montants calcules
/// ici, comme `inserer_lignes`).
pub fn inserer_lignes_sur(
    acces: &mut impl Acces,
    piece_id: &str,
    lignes: &[LignePieceInput],
    now: &str,
) -> Result<(), String> {
    let brutes: Vec<(String, String, f64, i64, f64, f64)> = lignes
        .iter()
        .map(|l| {
            (
                l.article_id.clone(),
                l.unite_vente_id.clone(),
                l.quantite,
                l.prix_unitaire,
                l.remise_pct,
                l.taux_tva,
            )
        })
        .collect();
    inserer_lignes_raw_sur(acces, piece_id, &brutes, now)
}

/// Ecrit les lignes d'une piece depuis des lignes deja lues
/// (conversion, duplication, avoir).
pub fn inserer_lignes_raw_sur(
    acces: &mut impl Acces,
    piece_id: &str,
    lignes: &[(String, String, f64, i64, f64, f64)],
    now: &str,
) -> Result<(), String> {
    let dossier = acces.dossier().to_string();
    for (art_id, uv_id, qte, prix, remise_pct, taux_tva) in lignes {
        let montant_brut = (*prix as f64 * qte).round() as i64;
        let remise_mt = (montant_brut as f64 * remise_pct / 100.0).round() as i64;
        let montant_ht = montant_brut - remise_mt;
        let montant_tva = (montant_ht as f64 * taux_tva).round() as i64;

        acces
            .executer(
                "INSERT INTO ligne_piece
                 (id, piece_id, article_id, unite_vente_id, quantite,
                  prix_unitaire, remise_pct, remise_montant,
                  taux_tva, montant_tva, montant_ht, cree_le, dossier_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    piece_id,
                    art_id.clone(),
                    uv_id.clone(),
                    *qte,
                    *prix,
                    *remise_pct,
                    remise_mt,
                    *taux_tva,
                    montant_tva,
                    montant_ht,
                    now,
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
    }
    Ok(())
}

/// L'en-tete d'une piece, tel que la conversion et la duplication le
/// relisent.
struct EnTete {
    tiers_id: String,
    type_piece: String,
    statut: String,
    remise_globale: f64,
    date_echeance: Option<String>,
    note: Option<String>,
    depot_id: Option<String>,
    numero: String,
}

fn lire_en_tete(acces: &mut impl Acces, piece_id: &str) -> Result<EnTete, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT tiers_id, type_piece, statut, remise_globale, date_echeance,
                    note, depot_id, numero
             FROM piece_commerciale WHERE id = ?1 AND dossier_id = ?2",
            &parametres![piece_id, dossier],
            |r| {
                Ok(EnTete {
                    tiers_id: r.get::<String>(0)?,
                    type_piece: r.get::<String>(1)?,
                    statut: r.get::<String>(2)?,
                    remise_globale: r.get::<f64>(3).unwrap_or(0.0),
                    date_echeance: r.get::<Option<String>>(4)?,
                    note: r.get::<Option<String>>(5)?,
                    depot_id: r.get::<Option<String>>(6)?,
                    numero: r.get::<String>(7)?,
                })
            },
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Pièce introuvable".to_string())
}

fn journaliser(
    acces: &mut impl Acces,
    evenement: &str,
    entite_type: &str,
    entite_id: &str,
    auteur: &str,
    valeur: String,
    now: &str,
) {
    let dossier = acces.dossier().to_string();
    let _ = acces.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,?2,?3,?4,?5,?6,'app',?7,?8)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            evenement,
            entite_type,
            entite_id,
            auteur,
            valeur,
            now,
            dossier
        ],
    );
}

// ---------------------------------------------------------------------
//  Les listes
// ---------------------------------------------------------------------

/// Une ligne de la page Pieces, cote client comme cote fournisseur.
///
/// `credit_ouvert` n'a de sens que pour un AVC ; la requete fournisseur
/// le rend a 0.
fn ligne_de_liste(r: &crate::base::Ligne<'_>, remisees: &Remisees) -> crate::base::Resultat<serde_json::Value> {
    let type_piece: String = r.get::<String>(1)?;
    let total_ht: i64 = r.get::<i64>(11)?;
    let total_paye: i64 = r.get::<i64>(13)?;
    let remise_g: f64 = r.get::<f64>(6).unwrap_or(0.0);
    let TotauxListe { net: total_net, tva: total_tva, remise: remise_mt, ttc: total_ttc } = totaux_de_liste(
        total_ht, r.get::<i64>(12)?, remisees.get(&r.get::<String>(0)?), remise_g, r.get::<i64>(23).unwrap_or(0));
    let statut: String = r.get::<String>(3)?;
    // Le reste d'un AVC est le credit non consomme (D44), jamais un
    // impaye ; celui d'un AVF, son credit tant qu'il n'est pas rembourse
    // (coeur).
    let reste = if type_piece == "avoir_client" {
        r.get::<i64>(16).unwrap_or(0)
    } else if type_piece == "avoir_fournisseur" {
        crate::coeur::calcul::credit_avoir_fournisseur(&statut, total_ttc)
    } else {
        crate::coeur::calcul::reste_exigible(total_ttc, total_paye)
    };
    Ok(serde_json::json!({
        "id":               r.get::<String>(0)?,
        "type_piece":       type_piece,
        "numero":           r.get::<String>(2)?,
        "statut":           statut,
        "date_piece":       r.get::<String>(4)?,
        "date_echeance":    r.get::<Option<String>>(5)?,
        "remise_globale":   remise_g,
        "note":             r.get::<Option<String>>(7)?,
        "tiers_id":         r.get::<String>(8)?,
        "tiers_nom":        r.get::<String>(9)?,
        "tiers_code":       r.get::<String>(10)?,
        "total_ht":         total_ht,
        "total_tva":        total_tva,
        "remise_montant":   remise_mt,
        "total_net":        total_net,
        "total_ttc":        total_ttc,
        "total_paye":       total_paye,
        "reste":            reste,
        "auteur_nom":       r.get::<Option<String>>(14)?,
        "piece_origine_id": r.get::<Option<String>>(15)?,
        "etat_livraison":   crate::livraisons::etat(
                              r.get::<f64>(17).unwrap_or(0.0),
                              r.get::<f64>(18).unwrap_or(0.0)),
        "reference":        r.get::<Option<String>>(19)?,
        "irrecouvrable":    r.get::<i64>(20).unwrap_or(0) != 0,
        "retour":           retours_de_liste(
                              r.get::<i64>(21).unwrap_or(0),
                              r.get::<i64>(22).unwrap_or(0),
                              r.get::<i64>(23).unwrap_or(0),
                              r.get::<i64>(24).unwrap_or(0),
                              r.get::<i64>(25).unwrap_or(0)),
        "encaisse":         encaisse_de_liste(total_paye, r.get::<i64>(24).unwrap_or(0)),
    }))
}

/// Les colonnes calculees communes aux deux listes. Meme ordre que
/// `ligne_de_liste` attend : 11 total_ht, 12 total_tva, 13 total_paye,
/// 14 auteur, 15 origine, 16 credit ouvert, 17 livre, 18 commande,
/// 19 reference du tiers.
const COLONNES_CALCULEES: &str = "
    CAST(COALESCE((SELECT SUM(lp.montant_ht)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(lp.montant_tva)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(pa.montant) FROM paiement pa
                   JOIN vente ve ON ve.id = pa.vente_id
                   WHERE ve.piece_id = pc.id), 0)
       + COALESCE((SELECT SUM(pf.montant) FROM paiement_fournisseur pf
                   WHERE pf.piece_id = pc.id), 0) AS BIGINT),
    u.nom,
    pc.piece_origine_id,
    CAST(COALESCE((SELECT SUM(av.montant) FROM avoir av
                   WHERE av.piece_id = pc.id AND av.statut = 'ouvert'), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(lp.quantite_livree)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0) AS DOUBLE PRECISION),
    CAST(COALESCE((SELECT SUM(lp.quantite)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0) AS DOUBLE PRECISION),
    pc.reference,
    CASE WHEN EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = pc.id AND v.statut = 'irrecouvrable') THEN 1 ELSE 0 END";

/// Suit `COLONNES_CALCULEES` dans les deux listes (base) et la liste
/// client de la fenetre. Ce que lisent `coeur::pieces::etat_retour` et
/// `ventiler_retour` :
///   21 credit des retours ;
///   22 argent sorti du tiroir pour eux — remboursement, reliquat
///      d'echange, et l'avoir de ces retours rembourse ensuite en
///      especes (sa sortie porte la piece AVC). Le mode « remboursement »
///      d'une facture a credit n'en sort pas ;
///   23 total de la vente derriere la piece ;
///   24 dette eteinte par les retours (paiements `mode = 'retour'`) ;
///   25 ce qui reste en avoir au client (les lignes `avoir` de ces
///      pieces AVC, sauf la part remboursee, deja comptee en 22).
/// Zero partout sur une piece sans vente (fournisseur, devis).
const RETOURS_SQL: &str = "
    CAST(COALESCE((SELECT SUM(rt.montant_credit) FROM retour rt
                   JOIN vente ve ON ve.id = rt.vente_id
                   WHERE ve.piece_id = pc.id), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(mc.montant) FROM mouvement_caisse mc
                   WHERE mc.sens = 'sortie'
                     AND ((mc.motif IN ('remboursement', 'remboursement_reliquat')
                           AND mc.operation_id IN (SELECT rt.id FROM retour rt
                                                   JOIN vente ve ON ve.id = rt.vente_id
                                                   WHERE ve.piece_id = pc.id))
                       OR (mc.motif = 'remboursement'
                           AND mc.operation_id IN (SELECT av.piece_id FROM avoir av
                                                   JOIN retour rt ON rt.id = av.retour_id
                                                   JOIN vente ve ON ve.id = rt.vente_id
                                                   WHERE ve.piece_id = pc.id)))), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(lv.prix_pratique * lv.quantite) FROM ligne_vente lv
                   JOIN vente ve ON ve.id = lv.vente_id
                   WHERE ve.piece_id = pc.id), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(pa.montant) FROM paiement pa
                   JOIN vente ve ON ve.id = pa.vente_id
                   WHERE ve.piece_id = pc.id AND pa.mode = 'retour'), 0) AS BIGINT),
    CAST(COALESCE((SELECT SUM(a.montant) FROM avoir a
                   WHERE a.statut <> 'rembourse'
                     AND a.piece_id IN (SELECT av.piece_id FROM avoir av
                                        JOIN retour rt ON rt.id = av.retour_id
                                        JOIN vente ve ON ve.id = rt.vente_id
                                        WHERE ve.piece_id = pc.id)), 0) AS BIGINT)";

/// L'argent vraiment encaisse sur la piece : `total_paye` moins la part
/// de la dette eteinte par un retour (paiement `mode = 'retour'`, 24).
/// `total_paye` la garde — c'est elle qui fait le reste du ; « Paye »
/// a l'ecran ne doit pas la compter comme de l'argent entre.
fn encaisse_de_liste(total_paye: i64, eteint_par_retour: i64) -> i64 {
    crate::coeur::calcul::encaisse(total_paye, eteint_par_retour)
}

/// Le champ `retour` d'une ligne de liste, lu en 21..25 : l'etat, et ou
/// est partie la valeur revenue (dette, argent, avoir, echange).
fn retours_de_liste(retourne: i64, argent: i64, vendu: i64, dette: i64, avoir: i64) -> serde_json::Value {
    let v = crate::coeur::pieces::ventiler_retour(retourne, dette, argent, avoir);
    serde_json::json!({
        "etat":      crate::coeur::pieces::etat_retour(vendu, retourne, argent),
        "montant":   retourne,
        "rembourse": argent,
        "dette":     v.dette,
        "avoir":     v.avoir,
        "echange":   v.echange,
    })
}

/// La vente derriere la piece est irrecouvrable. Un entier et pas un
/// booleen : PostgreSQL rend un bool sur EXISTS nu, SQLite un entier.
const IRRECOUVRABLE_SQL: &str =
    "EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = pc.id AND v.statut = 'irrecouvrable')";

#[allow(clippy::too_many_arguments)]
pub fn lire_toutes_pieces_client_sur_base(
    base: &mut Base,
    type_filtre: Option<String>,
    statut: Option<String>,
    recherche: Option<String>,
    date_debut: Option<String>,
    date_fin: Option<String>,
    montant_min: Option<i64>,
    montant_max: Option<i64>,
    impaye_seulement: Option<bool>,
    en_retard_seulement: Option<bool>,
    client_id: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let aujourd_hui = chrono::Local::now().format("%Y-%m-%d").to_string();
    let vide = |s: Option<String>| s.filter(|v| !v.is_empty());

    let sql = format!(
        "SELECT pc.id, pc.type_piece, pc.numero, pc.statut,
                pc.date_piece, pc.date_echeance, pc.remise_globale, pc.note,
                c.id, c.nom, c.code,
                {COLONNES_CALCULEES},
                {RETOURS_SQL}
         FROM piece_commerciale pc
         JOIN client c ON c.id = pc.tiers_id
         LEFT JOIN utilisateur u ON u.id = pc.auteur_id
         WHERE pc.tiers_type = 'client'
           AND pc.dossier_id = ?10
           AND (CAST(?1 AS TEXT) IS NULL
                OR (?1 = 'devis' AND pc.type_piece IN ('devis','proforma'))
                OR pc.type_piece = ?1)
           AND (CAST(?2 AS TEXT) IS NULL OR pc.statut = ?2)
           AND (CAST(?3 AS TEXT) IS NULL
                OR LOWER(pc.numero) LIKE LOWER('%' || ?3 || '%')
                OR LOWER(COALESCE(pc.reference, '')) LIKE LOWER('%' || ?3 || '%')
                OR LOWER(c.nom)     LIKE LOWER('%' || ?3 || '%')
                OR LOWER(c.code)    LIKE LOWER('%' || ?3 || '%')
                -- Lot D.10 : le code fige d'un passant rattache.
                OR LOWER(COALESCE(pc.tiers_code, '')) LIKE LOWER('%' || ?3 || '%'))
           AND (CAST(?4 AS TEXT) IS NULL OR pc.date_piece >= ?4)
           AND (CAST(?5 AS TEXT) IS NULL OR pc.date_piece <= ?5)
           AND (CAST(?6 AS TEXT) IS NULL OR pc.tiers_id = ?6)
           AND (CAST(?7 AS BIGINT) = 0
                OR (pc.statut NOT IN ('paye','annule','transfere')
                    AND NOT EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = pc.id AND v.statut = 'irrecouvrable')))
           AND (CAST(?8 AS BIGINT) = 0
                OR (pc.date_echeance IS NOT NULL
                    AND SUBSTR(pc.date_echeance, 1, 10) < ?9
                    AND pc.statut NOT IN ('paye','annule','transfere')
                    AND NOT EXISTS (SELECT 1 FROM vente v WHERE v.piece_id = pc.id AND v.statut = 'irrecouvrable')))
         ORDER BY pc.date_piece DESC, pc.cree_le DESC"
    );

    let remisees = lignes_remisees_sur(base, "client")?;
    let lignes = base
        .lire_plusieurs(
            &sql,
            &parametres![
                vide(type_filtre),
                vide(statut),
                vide(recherche),
                vide(date_debut),
                vide(date_fin),
                vide(client_id),
                (impaye_seulement == Some(true)) as i64,
                (en_retard_seulement == Some(true)) as i64,
                aujourd_hui,
                dossier
            ],
            |r| ligne_de_liste(r, &remisees),
        )
        .map_err(|e| e.0)?;

    // Filtre montant apres coup, comme la version SQLite : il porte sur
    // le net, qui se calcule apres la remise globale.
    Ok(lignes
        .into_iter()
        .filter(|p| {
            let net = p["total_net"].as_i64().unwrap_or(0);
            montant_min.map(|m| net >= m).unwrap_or(true)
                && montant_max.map(|m| net <= m).unwrap_or(true)
        })
        .collect())
}

pub fn lire_pieces_client_sur_base(
    base: &mut Base,
    client_id: String,
    type_filtre: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {
    lire_toutes_pieces_client_sur_base(
        base, type_filtre, None, None, None, None, None, None, None, None, Some(client_id),
    )
}

pub fn lire_toutes_pieces_fournisseur_sur_base(
    base: &mut Base,
    type_filtre: Option<String>,
    statut: Option<String>,
    recherche: Option<String>,
    fournisseur_id: Option<String>,
    date_debut: Option<String>,
    date_fin: Option<String>,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let vide = |s: Option<String>| s.filter(|v| !v.is_empty());

    let sql = format!(
        "SELECT pc.id, pc.type_piece, pc.numero, pc.statut,
                pc.date_piece, pc.date_echeance, pc.remise_globale, pc.note,
                -- Lot D.9 : le nom ecrit a l'emission, s'il a ete fige.
                f.id, COALESCE(pc.tiers_nom, f.nom), COALESCE(f.telephone, ''),
                {COLONNES_CALCULEES},
                {RETOURS_SQL}
         FROM piece_commerciale pc
         JOIN fournisseur f ON f.id = pc.tiers_id
         LEFT JOIN utilisateur u ON u.id = pc.auteur_id
         WHERE pc.tiers_type = 'fournisseur'
           AND pc.dossier_id = ?5
           AND (CAST(?1 AS TEXT) IS NULL OR pc.type_piece = ?1)
           AND (CAST(?2 AS TEXT) IS NULL OR pc.statut = ?2)
           AND (CAST(?3 AS TEXT) IS NULL
                OR LOWER(pc.numero) LIKE LOWER('%' || ?3 || '%')
                OR LOWER(COALESCE(pc.reference, '')) LIKE LOWER('%' || ?3 || '%')
                OR LOWER(f.nom)     LIKE LOWER('%' || ?3 || '%')
                OR LOWER(COALESCE(pc.tiers_nom, '')) LIKE LOWER('%' || ?3 || '%'))
           AND (CAST(?4 AS TEXT) IS NULL OR pc.tiers_id = ?4)
           AND (CAST(?6 AS TEXT) IS NULL OR pc.date_piece >= ?6)
           AND (CAST(?7 AS TEXT) IS NULL OR pc.date_piece <= ?7)
         ORDER BY pc.date_piece DESC, pc.cree_le DESC"
    );

    let remisees = lignes_remisees_sur(base, "fournisseur")?;
    base.lire_plusieurs(
        &sql,
        &parametres![
            vide(type_filtre),
            vide(statut),
            vide(recherche),
            vide(fournisseur_id),
            dossier,
            vide(date_debut),
            vide(date_fin)
        ],
        |r| ligne_de_liste(r, &remisees),
    )
    .map_err(|e| e.0)
}

pub fn lire_lignes_piece_sur_base(
    base: &mut Base,
    piece_id: String,
) -> Result<Vec<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    // `tiers_type` : voir la version `Connection` (lot C.7).
    base.lire_plusieurs(
        "SELECT lp.id, lp.article_id, a.nom,
                lp.unite_vente_id, uv.libelle, uv.facteur,
                lp.quantite, lp.prix_unitaire,
                lp.remise_pct, lp.remise_montant,
                lp.taux_tva, lp.montant_tva, lp.montant_ht,
                pc.tiers_type
         FROM ligne_piece lp
         JOIN piece_commerciale pc ON pc.id = lp.piece_id AND pc.dossier_id = lp.dossier_id
         JOIN article a ON a.id = lp.article_id
         JOIN unite_vente uv ON uv.id = lp.unite_vente_id
         WHERE lp.piece_id = ?1 AND lp.dossier_id = ?2 ORDER BY lp.cree_le",
        &parametres![piece_id, dossier],
        |r| {
            Ok(serde_json::json!({
                "id":             r.get::<String>(0)?,
                "article_id":     r.get::<String>(1)?,
                "article_nom":    r.get::<String>(2)?,
                "unite_vente_id": r.get::<String>(3)?,
                "unite_libelle":  r.get::<String>(4)?,
                "facteur":        r.get::<f64>(5)?,
                "quantite":       r.get::<f64>(6)?,
                "prix_unitaire":  r.get::<i64>(7)?,
                "remise_pct":     r.get::<f64>(8)?,
                "remise_montant": r.get::<i64>(9)?,
                "taux_tva":       r.get::<f64>(10)?,
                "montant_tva":    r.get::<i64>(11)?,
                "montant_ht":     r.get::<i64>(12)?,
                "tiers_type":     r.get::<String>(13)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

// ---------------------------------------------------------------------
//  Creer
// ---------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn creer_piece_sur_base(
    base: &mut Base,
    client_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    depot_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    creer_piece_colonnes_sur_base(
        base, None, client_id, type_piece, lignes, remise_globale, date_echeance, note, piece_origine_id, depot_id,
        date_piece,
    )
}

/// `creer_piece_sur_base`, avec les colonnes choisies a la saisie (D58),
/// gardees avec la piece dans la meme transaction. `None` : la piece
/// suit le reglage de son genre.
#[allow(clippy::too_many_arguments)]
pub fn creer_piece_colonnes_sur_base(
    base: &mut Base,
    colonnes: Option<Vec<String>>,
    client_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    depot_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    verifier_lignes_piece(&lignes)?;
    verifier_tva_piece(crate::assistant::tva_boutique_sur(base), &type_piece, &lignes)?;
    let colonnes = colonnes.map(|c| crate::coeur::documents::valider_colonnes(&c)).transpose()?;
    let dossier = base.dossier().to_string();
    let auteur = id_utilisateur_courant_sur(base);
    let depot = depot_de_piece_sur(base, depot_id);
    let now = maintenant_iso();
    let (date_piece, _) = crate::argent::date_de_la_piece(&now, date_piece.as_deref())?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let remise_g = remise_globale.unwrap_or(0.0);
    let statut = statut_initial(&type_piece, false);

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let numero = reserver_numero_sur(&mut tx, &type_piece)?;

    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,?2,?3,?4,'client',?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,'app',?15)",
        &parametres![
            piece_id.clone(),
            type_piece.clone(),
            numero.clone(),
            statut,
            client_id.clone(),
            depot,
            piece_origine_id,
            auteur,
            date_piece,
            date_echeance,
            remise_g,
            note,
            now.clone(),
            now.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    inserer_lignes_sur(&mut tx, &piece_id, &lignes, &now)?;
    if let Some(c) = &colonnes {
        crate::documents::poser_colonnes_piece_sur(&mut tx, &piece_id, c)?;
    }

    // Un AVC cree a la main est un GESTE COMMERCIAL (D47) : il cree
    // son credit, sinon le client repart avec un document et rien a
    // depenser.
    if type_piece == "avoir_client" {
        let montant: i64 = tx
            .lire_une(
                "SELECT CAST(COALESCE(SUM(montant_ht + montant_tva), 0) AS BIGINT)
                 FROM ligne_piece WHERE piece_id = ?1 AND dossier_id = ?2",
                &parametres![piece_id.clone(), dossier.clone()],
                |r| r.get::<i64>(0),
            )
            .map_err(|e| e.0)?
            .unwrap_or(0);

        if montant > 0 {
            tx.executer(
                "INSERT INTO avoir
                 (id, client_id, piece_id, montant, statut, cree_le, origine, dossier_id)
                 VALUES (?1, ?2, ?3, ?4, 'ouvert', ?5, 'geste_commercial', ?6)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    client_id,
                    piece_id.clone(),
                    montant,
                    now,
                    dossier
                ],
            )
            .map_err(|e| e.0)?;
        }
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({ "id": piece_id, "numero": numero, "statut": statut }))
}

#[allow(clippy::too_many_arguments)]
pub fn creer_piece_fournisseur_sur_base(
    base: &mut Base,
    fournisseur_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    creer_piece_fournisseur_colonnes_sur_base(
        base, None, fournisseur_id, type_piece, lignes, remise_globale, date_echeance, note, piece_origine_id,
        date_piece,
    )
}

/// `creer_piece_fournisseur_sur_base`, avec les colonnes (D58).
#[allow(clippy::too_many_arguments)]
pub fn creer_piece_fournisseur_colonnes_sur_base(
    base: &mut Base,
    colonnes: Option<Vec<String>>,
    fournisseur_id: String,
    type_piece: String,
    lignes: Vec<LignePieceInput>,
    remise_globale: Option<f64>,
    date_echeance: Option<String>,
    note: Option<String>,
    piece_origine_id: Option<String>,
    date_piece: Option<String>,
) -> Result<serde_json::Value, String> {
    verifier_lignes_piece(&lignes)?;
    let colonnes = colonnes.map(|c| crate::coeur::documents::valider_colonnes(&c)).transpose()?;
    // Le « Fournisseur divers » n'a que les FAF payees de ses achats :
    // une piece a la main (BCF, BRF, FAF a credit) rouvrirait la dette
    // envers personne.
    crate::coeur::tiers::refuser_si_fournisseur_divers(
        crate::achats::est_fournisseur_divers_sur(base, &fournisseur_id)?,
        "une pièce saisie à la main",
    )?;
    let dossier = base.dossier().to_string();
    let auteur = id_utilisateur_courant_sur(base);
    let now = maintenant_iso();
    let (date_piece, _) = crate::argent::date_de_la_piece(&now, date_piece.as_deref())?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let remise_g = remise_globale.unwrap_or(0.0);
    let statut = statut_initial(&type_piece, false);

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let numero = reserver_numero_sur(&mut tx, &type_piece)?;

    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,?2,?3,?4,'fournisseur',?5,?6,?7,?8,?9,?10,?11,?12,?13,'app',?14)",
        &parametres![
            piece_id.clone(),
            type_piece,
            numero.clone(),
            statut,
            fournisseur_id,
            piece_origine_id,
            auteur,
            date_piece,
            date_echeance,
            remise_g,
            note,
            now.clone(),
            now.clone(),
            dossier
        ],
    )
    .map_err(|e| e.0)?;

    inserer_lignes_sur(&mut tx, &piece_id, &lignes, &now)?;
    if let Some(c) = &colonnes {
        crate::documents::poser_colonnes_piece_sur(&mut tx, &piece_id, c)?;
    }
    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({ "id": piece_id, "numero": numero, "statut": statut }))
}

// ---------------------------------------------------------------------
//  Convertir
// ---------------------------------------------------------------------

/// Les conversions permises, et rien d'autre. Meme table que
/// `convertir_piece` — elle n'est pas dupliquee, elle est deplacee ici
/// pour que les deux chemins la partagent.
fn conversion_permise(source: &str, cible: &str) -> bool {
    matches!(
        (source, cible),
        ("devis", "commande_client")
            | ("proforma", "commande_client")
            | ("devis", "facture")
            | ("proforma", "facture")
            | ("commande_client", "bon_livraison")
            | ("commande_client", "facture")
            | ("bon_livraison", "facture")
            | ("bon_commande_fournisseur", "bon_reception")
            | ("bon_reception", "facture_fournisseur")
    )
}

pub fn convertir_piece_sur_base(
    base: &mut Base,
    piece_id: String,
    nouveau_type: String,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let src = lire_en_tete(base, &piece_id)?;

    // Le depot suit la chaine.
    let depot = depot_de_piece_sur(base, src.depot_id.clone());

    // Un seul transfert par piece — statut ET descendant reel.
    let deja = descendant_actif_sur(base, &piece_id);
    crate::coeur::pieces::peut_transferer(&src.statut, deja.as_deref())?;
    crate::coeur::pieces::peut_transferer_un_bon(&src.type_piece, &src.statut)?;

    if !conversion_permise(&src.type_piece, &nouveau_type) {
        return Err(format!(
            "Conversion {} → {} non autorisée",
            src.type_piece, nouveau_type
        ));
    }

    let lignes = lire_lignes_raw_sur(base, &piece_id)?;
    let now = maintenant_iso();
    let auteur = id_utilisateur_courant_sur(base);
    let statut_nouveau = statut_initial(&nouveau_type, true);

    let mut tx = base.transaction().map_err(|e| e.0)?;

    tx.executer(
        "UPDATE piece_commerciale SET statut = 'transfere', modifie_le = ?1
         WHERE id = ?2 AND dossier_id = ?3",
        &parametres![now.clone(), piece_id.clone(), dossier.clone()],
    )
    .map_err(|e| e.0)?;

    let nouvelle_id = uuid::Uuid::new_v4().to_string();
    let numero = reserver_numero_sur(&mut tx, &nouveau_type)?;

    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,'app',?16)",
        &parametres![
            nouvelle_id.clone(),
            nouveau_type.clone(),
            numero.clone(),
            statut_nouveau,
            tiers_type_de(&nouveau_type),
            src.tiers_id.clone(),
            depot,
            piece_id.clone(),
            auteur.clone(),
            now.clone(),
            src.date_echeance.clone(),
            src.remise_globale,
            src.note.clone(),
            now.clone(),
            now.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    inserer_lignes_raw_sur(&mut tx, &nouvelle_id, &lignes, &now)?;
    crate::documents::recopier_colonnes_piece_sur(&mut tx, &piece_id, &nouvelle_id)?;

    // Emettre un BL, c'est constater que la marchandise part : il nait
    // entierement livre, par le MEME chemin que la saisie ligne a ligne
    // — c'est lui qui sort le stock.
    if nouveau_type == "bon_livraison" {
        crate::livraisons::marquer_entierement_livre_sur(&mut tx, &nouvelle_id)?;
    }

    // Facture issue d'un BL entierement livre : elle herite de l'etat.
    if nouveau_type == "facture" && src.type_piece == "bon_livraison" {
        let (livree, commandee): (f64, f64) = tx
            .lire_une(
                "SELECT CAST(COALESCE(SUM(quantite_livree), 0) AS DOUBLE PRECISION),
                        CAST(COALESCE(SUM(quantite), 0) AS DOUBLE PRECISION)
                 FROM ligne_piece WHERE piece_id = ?1 AND dossier_id = ?2",
                &parametres![piece_id.clone(), dossier.clone()],
                |r| Ok((r.get::<f64>(0)?, r.get::<f64>(1)?)),
            )
            .ok()
            .flatten()
            .unwrap_or((0.0, 0.0));

        if crate::livraisons::etat(livree, commandee) == "livre" {
            let _ = tx.executer(
                "UPDATE ligne_piece SET quantite_livree = quantite
                 WHERE piece_id = ?1 AND dossier_id = ?2",
                &parametres![nouvelle_id.clone(), dossier.clone()],
            );
        }
    }

    journaliser(
        &mut tx,
        "piece_convertie",
        "piece_commerciale",
        &nouvelle_id,
        &auteur,
        format!(
            r#"{{"source":"{}","destination":"{}","numero":"{}"}}"#,
            piece_id, nouvelle_id, numero
        ),
        &now,
    );

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "id":         nouvelle_id,
        "numero":     numero,
        "statut":     statut_nouveau,
        "type_piece": nouveau_type,
    }))
}

pub fn convertir_commande_en_livraison_et_facture_sur_base(
    base: &mut Base,
    piece_id: String,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let src = lire_en_tete(base, &piece_id)?;
    let depot = depot_de_piece_sur(base, src.depot_id.clone());

    if src.type_piece != "commande_client" {
        return Err(
            "Seule une commande client produit un bon de livraison et une \
             facture ensemble."
                .to_string(),
        );
    }
    let deja = descendant_actif_sur(base, &piece_id);
    crate::coeur::pieces::peut_transferer(&src.statut, deja.as_deref())?;

    let lignes = lire_lignes_raw_sur(base, &piece_id)?;
    if lignes.is_empty() {
        return Err("Cette commande n'a aucune ligne".to_string());
    }

    let now = maintenant_iso();
    let auteur = id_utilisateur_courant_sur(base);

    let mut tx = base.transaction().map_err(|e| e.0)?;

    // Reserves DANS la transaction : un echec plus bas rend aussi les
    // numeros, la serie n'a pas de trou.
    let numero_bl = reserver_numero_sur(&mut tx, "bon_livraison")?;
    let numero_fac = reserver_numero_sur(&mut tx, "facture")?;
    let bl_id = uuid::Uuid::new_v4().to_string();
    let fac_id = uuid::Uuid::new_v4().to_string();

    // ---- 1. Bon de livraison, ne 'transfere' : sa facture suit dans
    // la meme transaction, il a deja donne tout ce qu'il avait.
    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,'bon_livraison',?2,'transfere','client',?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'app',?13)",
        &parametres![
            bl_id.clone(),
            numero_bl.clone(),
            src.tiers_id.clone(),
            depot.clone(),
            piece_id.clone(),
            auteur.clone(),
            now.clone(),
            src.date_echeance.clone(),
            src.remise_globale,
            src.note.clone(),
            now.clone(),
            now.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    inserer_lignes_raw_sur(&mut tx, &bl_id, &lignes, &now)?;
    crate::documents::recopier_colonnes_piece_sur(&mut tx, &piece_id, &bl_id)?;

    // ---- 2. Facture, issue du BL, en brouillon : ses effets viennent
    // a `valider_facture`.
    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          piece_origine_id, auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,'facture',?2,'brouillon','client',?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'app',?13)",
        &parametres![
            fac_id.clone(),
            numero_fac.clone(),
            src.tiers_id.clone(),
            depot,
            bl_id.clone(),
            auteur.clone(),
            now.clone(),
            src.date_echeance.clone(),
            src.remise_globale,
            src.note.clone(),
            now.clone(),
            now.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    inserer_lignes_raw_sur(&mut tx, &fac_id, &lignes, &now)?;
    crate::documents::recopier_colonnes_piece_sur(&mut tx, &piece_id, &fac_id)?;

    // ---- 3. Axe livraison : le BL sort la marchandise, la facture
    // herite de l'etat sans rien constater.
    for id in [&bl_id, &fac_id] {
        crate::livraisons::marquer_entierement_livre_sur(&mut tx, id)?;
    }

    // ---- 4. Fermer la commande.
    tx.executer(
        "UPDATE piece_commerciale SET statut = 'transfere', modifie_le = ?1
         WHERE id = ?2 AND dossier_id = ?3",
        &parametres![now.clone(), piece_id.clone(), dossier],
    )
    .map_err(|e| e.0)?;

    journaliser(
        &mut tx,
        "commande_livree_facturee",
        "piece_commerciale",
        &piece_id,
        &auteur,
        format!(r#"{{"bon_livraison":"{}","facture":"{}"}}"#, numero_bl, numero_fac),
        &now,
    );

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "bon_livraison": { "id": bl_id,  "numero": numero_bl },
        "facture":       { "id": fac_id, "numero": numero_fac },
    }))
}

// ---------------------------------------------------------------------
//  Statut, modification, annulation, duplication
// ---------------------------------------------------------------------

pub fn changer_statut_piece_sur_base(
    base: &mut Base,
    piece_id: String,
    nouveau_statut: String,
) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let en_tete = lire_en_tete(base, &piece_id)?;
    // Emettre un bon, c'est constater que la marchandise bouge : il
    // nait entierement livre, dans la MEME transaction que le statut.
    let emet_un_bon =
        crate::coeur::pieces::changement_de_statut(&en_tete.type_piece, &en_tete.statut, &nouveau_statut)?;

    let mut tx = base.transaction().map_err(|e| e.0)?;
    tx.executer(
        "UPDATE piece_commerciale SET statut = ?1, modifie_le = ?2
         WHERE id = ?3 AND dossier_id = ?4",
        &parametres![nouveau_statut, maintenant_iso(), piece_id.clone(), dossier],
    )
    .map_err(|e| e.0)?;
    if emet_un_bon {
        crate::livraisons::marquer_entierement_livre_sur(&mut tx, &piece_id)?;
    }
    tx.valider().map_err(|e| e.0)
}

/// Meme geste, sur `Base`. Voir `modifier_piece` pour la regle des
/// deux dates : celle de l'affaire bouge, celle du tiroir non.
pub fn modifier_piece_sur_base(
    base: &mut Base,
    piece_id: String,
    note: Option<String>,
    date_echeance: Option<String>,
    remise_globale: Option<f64>,
    lignes: Option<Vec<LignePieceInput>>,
    date_piece: Option<String>,
) -> Result<(), String> {
    modifier_piece_colonnes_sur_base(base, None, piece_id, note, date_echeance, remise_globale, lignes, date_piece)
}

/// `modifier_piece_sur_base`, avec les colonnes choisies dans la
/// modification (D58). `None` : celles de la piece ne bougent pas — la
/// modification ne reprend jamais celles du genre.
#[allow(clippy::too_many_arguments)]
pub fn modifier_piece_colonnes_sur_base(
    base: &mut Base,
    colonnes: Option<Vec<String>>,
    piece_id: String,
    note: Option<String>,
    date_echeance: Option<String>,
    remise_globale: Option<f64>,
    lignes: Option<Vec<LignePieceInput>>,
    date_piece: Option<String>,
) -> Result<(), String> {
    if let Some(ls) = lignes.as_deref() { verifier_lignes_piece(ls)?; }
    let colonnes = colonnes.map(|c| crate::coeur::documents::valider_colonnes(&c)).transpose()?;
    let dossier = base.dossier().to_string();
    let en_tete = lire_en_tete(base, &piece_id)?;

    // Immuabilite : une piece engageante est figee des son emission.
    crate::coeur::pieces::peut_modifier(&en_tete.type_piece, &en_tete.statut)?;

    // Meme regle pure que cote fenetre : pas de futur, pas de recul
    // au-dela de la fenetre. La permission, elle, est au serveur.
    let date_piece = date_piece.filter(|d| !d.trim().is_empty());
    if let Some(d) = date_piece.as_deref() {
        crate::coeur::dates::verifier_date_saisie_maintenant(d)?;
    }

    let now = maintenant_iso();
    let mut tx = base.transaction().map_err(|e| e.0)?;

    tx.executer(
        "UPDATE piece_commerciale
         SET note = ?1, date_echeance = ?2,
             remise_globale = COALESCE(CAST(?3 AS DOUBLE PRECISION), remise_globale),
             date_piece = COALESCE(CAST(?7 AS TEXT), date_piece),
             modifie_le = ?4
         WHERE id = ?5 AND dossier_id = ?6",
        &parametres![note, date_echeance, remise_globale, now.clone(), piece_id.clone(), dossier.clone(),
                     date_piece],
    )
    .map_err(|e| e.0)?;

    if let Some(nouvelles) = lignes {
        tx.executer(
            "DELETE FROM ligne_piece WHERE piece_id = ?1 AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier],
        )
        .map_err(|e| e.0)?;
        inserer_lignes_sur(&mut tx, &piece_id, &nouvelles, &now)?;
    }
    if let Some(c) = &colonnes {
        crate::documents::poser_colonnes_piece_sur(&mut tx, &piece_id, c)?;
    }

    tx.valider().map_err(|e| e.0)
}

/// Voir `rouvrir_la_source`.
fn rouvrir_la_source_sur(acces: &mut impl Acces, piece_id: &str, now: &str) -> Result<(), String> {
    let dossier = acces.dossier().to_string();
    let source: Option<(String, String)> = acces
        .lire_une(
            "SELECT s.id, s.statut FROM piece_commerciale p
             JOIN piece_commerciale s ON s.id = p.piece_origine_id
             WHERE p.id = ?1 AND p.dossier_id = ?2 AND s.dossier_id = ?2",
            &parametres![piece_id, dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
        )
        .map_err(|e| e.0)?;
    let Some((source_id, statut)) = source else { return Ok(()) };
    let autre = descendant_actif_sur(acces, &source_id).is_some();
    if crate::coeur::pieces::source_a_rouvrir(&statut, autre) {
        acces
            .executer(
                "UPDATE piece_commerciale SET statut = 'emis', modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
                &parametres![now, source_id, dossier],
            )
            .map_err(|e| e.0)?;
    }
    Ok(())
}

pub fn annuler_piece_sur_base(
    base: &mut Base,
    piece_id: String,
    motif: Option<String>,
) -> Result<(), String> {
    let dossier = base.dossier().to_string();
    let en_tete = lire_en_tete(base, &piece_id)?;

    // Une piece qui a produit des ecritures ne s'annule pas : la
    // correction passe par un avoir.
    let a_produit_effets: bool = base
        .lire_une(
            "SELECT EXISTS(
                 SELECT 1 FROM vente WHERE piece_id = ?1 AND dossier_id = ?2
                 UNION ALL
                 SELECT 1 FROM paiement_fournisseur WHERE piece_id = ?1 AND dossier_id = ?2
                 UNION ALL
                 SELECT 1 FROM piece_commerciale WHERE piece_origine_id = ?1
                    AND statut <> 'annule' AND dossier_id = ?2
             )",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<bool>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(false);

    crate::coeur::pieces::peut_annuler(&en_tete.type_piece, &en_tete.statut, a_produit_effets)?;
    let stock_bouge: i64 = base
        .lire_une(
            "SELECT COUNT(*) FROM mouvement_stock WHERE operation_id = ?1 AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    crate::coeur::pieces::refuser_si_stock_bouge(&en_tete.type_piece, stock_bouge > 0)?;

    // Un AVC porte un credit (D44) que le controle ci-dessus ne voit
    // pas : on refuse plutot que d'effacer l'argent du client.
    let credit_ouvert: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT) FROM avoir
             WHERE piece_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    if credit_ouvert > 0 {
        return Err(format!(
            "Cet avoir porte encore {} F de crédit non consommé. \
             Le rembourser au client, ou attendre qu'il l'utilise, \
             avant d'annuler la pièce.",
            credit_ouvert
        ));
    }

    let now = maintenant_iso();
    let auteur = id_utilisateur_courant_sur(base);

    // Acompte deja encaisse : il ressort du tiroir, ce qui exige une
    // caisse ouverte (D46).
    let acompte: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS BIGINT)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1 AND p.mode <> 'avoir' AND v.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    let session = if acompte > 0 {
        Some(crate::caisses::exiger_sur(base, None)?)
    } else {
        None
    };

    let mut tx = base.transaction().map_err(|e| e.0)?;

    if let Some(sid) = session {
        tx.executer(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif, libelle,
              date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1,?2,'sortie','especes',?3,'remboursement',
                     'Annulation — acompte rendu',?4,?5,?6,'app',?7)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                sid,
                acompte,
                now.clone(),
                now.clone(),
                auteur.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
    }

    // Un bon emis avait fait bouger le stock : l'annuler le ramene.
    if crate::coeur::pieces::constate_le_stock(&en_tete.type_piece) {
        crate::livraisons::marquer_rien_livre_sur(&mut tx, &piece_id)?;
    }

    tx.executer(
        "UPDATE piece_commerciale
         SET statut = 'annule', note = COALESCE(CAST(?1 AS TEXT), note), modifie_le = ?2
         WHERE id = ?3 AND dossier_id = ?4",
        &parametres![motif.clone(), now.clone(), piece_id.clone(), dossier],
    )
    .map_err(|e| e.0)?;
    rouvrir_la_source_sur(&mut tx, &piece_id, &now)?;

    journaliser(
        &mut tx,
        "piece_annulee",
        "piece_commerciale",
        &piece_id,
        &auteur,
        format!(
            r#"{{"type":"{}","motif":"{}"}}"#,
            en_tete.type_piece,
            motif.as_deref().unwrap_or("")
        ),
        &now,
    );

    tx.valider().map_err(|e| e.0)
}

pub fn dupliquer_piece_sur_base(
    base: &mut Base,
    piece_id: String,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let src = lire_en_tete(base, &piece_id)?;
    let depot = depot_de_piece_sur(base, src.depot_id.clone());
    let lignes = lire_lignes_raw_sur(base, &piece_id)?;
    let now = maintenant_iso();
    let auteur = id_utilisateur_courant_sur(base);
    let nouvelle_id = uuid::Uuid::new_v4().to_string();

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let numero = reserver_numero_sur(&mut tx, &src.type_piece)?;

    // `piece_origine_id` reste NULL : une copie n'est pas une piece
    // ISSUE de l'originale. Le lien vit dans le journal.
    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id, depot_id,
          auteur_id, date_piece, date_echeance,
          remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,?2,?3,'brouillon',?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'app',?14)",
        &parametres![
            nouvelle_id.clone(),
            src.type_piece.clone(),
            numero.clone(),
            tiers_type_de(&src.type_piece),
            src.tiers_id.clone(),
            depot,
            auteur.clone(),
            now.clone(),
            src.date_echeance.clone(),
            src.remise_globale,
            src.note
                .clone()
                .map(|n| format!("[Copie] {}", n))
                .unwrap_or_else(|| "[Copie]".to_string()),
            now.clone(),
            now.clone(),
            dossier
        ],
    )
    .map_err(|e| e.0)?;

    inserer_lignes_raw_sur(&mut tx, &nouvelle_id, &lignes, &now)?;
    crate::documents::recopier_colonnes_piece_sur(&mut tx, &piece_id, &nouvelle_id)?;

    journaliser(
        &mut tx,
        "piece_dupliquee",
        "piece_commerciale",
        &nouvelle_id,
        &auteur,
        format!(r#"{{"copie_de":"{}","numero":"{}"}}"#, piece_id, numero),
        &now,
    );

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({ "id": nouvelle_id, "numero": numero, "statut": "brouillon" }))
}

// ---------------------------------------------------------------------
//  Lectures : donnees d'impression, fiche client, liens vente/piece
// ---------------------------------------------------------------------

pub fn lire_donnees_piece_sur_base(
    base: &mut Base,
    piece_id: String,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();

    // La piece seule d'abord, puis le tiers dans la bonne table : un
    // JOIN client rendait zero ligne pour une piece fournisseur.
    let (pc_id, type_piece, numero, statut, date_piece, date_echeance,
         remise_globale, note, tiers_type, tiers_id, auteur_nom):
        (String, String, String, String, String, Option<String>,
         f64, Option<String>, String, String, Option<String>) = base
        .lire_une(
            "SELECT pc.id, pc.type_piece, pc.numero, pc.statut,
                    pc.date_piece, pc.date_echeance, pc.remise_globale, pc.note,
                    pc.tiers_type, pc.tiers_id, u.nom
             FROM piece_commerciale pc
             LEFT JOIN utilisateur u ON u.id = pc.auteur_id
             WHERE pc.id = ?1 AND pc.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<String>(3)?,
                    r.get::<String>(4)?,
                    r.get::<Option<String>>(5)?,
                    r.get::<f64>(6).unwrap_or(0.0),
                    r.get::<Option<String>>(7)?,
                    r.get::<String>(8)?,
                    r.get::<String>(9)?,
                    r.get::<Option<String>>(10)?,
                ))
            },
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Pièce introuvable".to_string())?;

    type Tiers = (String, Option<String>, Option<String>, Option<String>, Option<String>);
    let lire_tiers = |r: &crate::base::Ligne<'_>| -> crate::base::Resultat<Tiers> {
        Ok((
            r.get::<String>(0)?,
            r.get::<Option<String>>(1)?,
            r.get::<Option<String>>(2)?,
            r.get::<Option<String>>(3)?,
            r.get::<Option<String>>(4)?,
        ))
    };
    let (tiers_nom, tiers_code, tiers_telephone, tiers_adresse, tiers_nif): Tiers =
        if tiers_type == "client" {
            base.lire_une(
                // D35 : le nom ecrit a l'emission, s'il a ete fige
                // (passage::figer_noms_sur) ; sinon la fiche. Lot D.10 : le
                // code aussi (une facture d'un passant rattache a un client
                // garde son PAS-…).
                "SELECT COALESCE((SELECT p.tiers_nom FROM piece_commerciale p
                                  WHERE p.id = ?3 AND p.dossier_id = ?2), nom),
                        COALESCE((SELECT p.tiers_code FROM piece_commerciale p
                                  WHERE p.id = ?3 AND p.dossier_id = ?2), code),
                        telephone, adresse, nif FROM client
                 WHERE id = ?1 AND dossier_id = ?2",
                &parametres![tiers_id.clone(), dossier.clone(), piece_id.clone()],
                lire_tiers,
            )
            .map_err(|e| e.0)?
            .ok_or_else(|| "Client introuvable".to_string())?
        } else {
            base.lire_une(
                // Lot D.9 : le nom du fournisseur ecrit a l'emission, s'il a
                // ete fige (fournisseurs::figer_noms_sur) ; sinon la fiche.
                "SELECT COALESCE((SELECT p.tiers_nom FROM piece_commerciale p
                                  WHERE p.id = ?3 AND p.dossier_id = ?2), nom),
                        CAST(NULL AS TEXT), telephone, adresse, nif FROM fournisseur
                 WHERE id = ?1 AND dossier_id = ?2",
                &parametres![tiers_id.clone(), dossier.clone(), piece_id.clone()],
                lire_tiers,
            )
            .map_err(|e| e.0)?
            .ok_or_else(|| "Fournisseur introuvable".to_string())?
        };
    // Une piece emise a un passant n'imprime ni telephone, ni adresse, ni
    // NIF : il n'en avait pas laisse (lot D.10 — la fiche a pu etre
    // promue ou rattachee depuis).
    let tiers_telephone = crate::passage::coordonnee_a_imprimer(&tiers_nom, tiers_telephone);
    let tiers_adresse = crate::passage::coordonnee_a_imprimer(&tiers_nom, tiers_adresse);
    let tiers_nif = crate::passage::coordonnee_a_imprimer(&tiers_nom, tiers_nif);

    // La reference du tiers, lue a part — meme raison que cote fenetre.
    let reference: Option<String> = base
        .lire_une(
            "SELECT reference FROM piece_commerciale WHERE id = ?1 AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<Option<String>>(0),
        )
        .ok()
        .flatten()
        .flatten();

    // Cles `client_*` conservees : le generateur HTML ne distingue pas
    // encore client et fournisseur. D35 : ni « Client de passage » sur le
    // papier, mais le code.
    let (tiers_nom, tiers_code) = crate::passage::tiers_a_imprimer(tiers_nom, tiers_code);
    let piece = serde_json::json!({
        "id":             pc_id,
        "type_piece":     type_piece,
        "numero":         numero,
        "reference":      reference,
        "statut":         statut,
        "date_piece":     date_piece,
        "date_echeance":  date_echeance,
        "remise_globale": remise_globale,
        "note":           note,
        "tiers_type":     tiers_type,
        "client_id":      tiers_id,
        "client_nom":     tiers_nom,
        "client_code":    tiers_code,
        "client_telephone": tiers_telephone,
        "client_adresse": tiers_adresse,
        "client_nif":     tiers_nif,
        "auteur_nom":     auteur_nom,
        // D58 : les colonnes gardees avec la piece, ou null (son genre).
        "colonnes":       crate::documents::colonnes_de_piece_sur(base, &piece_id)?,
    });

    let mut lignes: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT a.nom, uv.libelle, lp.quantite, lp.prix_unitaire,
                    lp.remise_pct, lp.remise_montant,
                    lp.taux_tva, lp.montant_tva, lp.montant_ht, a.code_barre
             FROM ligne_piece lp
             JOIN article a ON a.id = lp.article_id
             JOIN unite_vente uv ON uv.id = lp.unite_vente_id
             WHERE lp.piece_id = ?1 AND lp.dossier_id = ?2 ORDER BY lp.cree_le",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| {
                let taux_tva: f64 = r.get::<f64>(6)?;
                let montant_ht: i64 = r.get::<i64>(8)?;
                let montant_tva_raw: i64 = r.get::<i64>(7)?;
                // Filet : TVA ajoutee au HT si elle n'a pas ete stockee.
                let montant_tva = if montant_tva_raw == 0 && taux_tva > 0.0 {
                    (montant_ht as f64 * taux_tva).round() as i64
                } else {
                    montant_tva_raw
                };
                Ok(serde_json::json!({
                    "article_nom":    r.get::<String>(0)?,
                    "unite_libelle":  r.get::<String>(1)?,
                    "quantite":       r.get::<f64>(2)?,
                    "prix_unitaire":  r.get::<i64>(3)?,
                    "remise_pct":     r.get::<f64>(4)?,
                    "remise_montant": r.get::<i64>(5)?,
                    "taux_tva":       taux_tva,
                    "montant_tva":    montant_tva,
                    "montant_ht":     montant_ht,
                    "article_reference": r.get::<Option<String>>(9)?,
                }))
            },
        )
        .map_err(|e| e.0)?;
    if lignes.is_empty() && piece["type_piece"] == "avoir_client" {
        let montant: i64 = base
            .lire_une(
                "SELECT montant FROM avoir WHERE piece_id = ?1 AND dossier_id = ?2",
                &parametres![piece_id.clone(), dossier.clone()],
                |r| r.get::<i64>(0),
            )
            .ok()
            .flatten()
            .unwrap_or(0);
        lignes.push(ligne_d_avoir_accorde(montant, piece["note"].as_str()));
    }

    // Une seule definition des totaux — voir la version fenetre.
    let remise_g = piece["remise_globale"].as_f64().unwrap_or(0.0);
    let t = totaux(&lignes_de_total(&lignes), remise_g);
    let vendu: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(lv.prix_pratique * lv.quantite), 0) AS BIGINT)
             FROM ligne_vente lv JOIN vente v ON v.id = lv.vente_id
             WHERE v.piece_id = ?1 AND v.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    let total_ttc = total_du(t.ttc(), vendu);

    // Cote client, le paye passe par la vente ; cote fournisseur, par
    // `paiement_fournisseur.piece_id` (D36/D38). Tous les modes, avoir
    // compris — voir la version fenetre.
    let total_paye: i64 = if tiers_type == "client" {
        base.lire_une(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS BIGINT)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1 AND v.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
    } else {
        base.lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement_fournisseur WHERE piece_id = ?1 AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
    }
    .map_err(|e| e.0)?
    .unwrap_or(0);
    let reste_du = crate::coeur::calcul::reste_exigible(total_ttc, total_paye);
    // La part eteinte par un retour — voir la version fenetre.
    let eteint_par_retour: i64 = if tiers_type == "client" {
        base.lire_une(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS BIGINT)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1 AND p.mode = 'retour' AND v.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0)
    } else {
        0
    };
    let regle_par_avoir: i64 = if tiers_type == "client" {
        base.lire_une(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS BIGINT)
             FROM paiement p
             JOIN vente v ON v.id = p.vente_id
             WHERE v.piece_id = ?1 AND p.mode = 'avoir' AND v.dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0)
    } else {
        0
    };

    // `parametres_societe` n'est pas cloisonnee : une installation, une
    // societe qui imprime.
    let societe = base
        .lire_une(
            "SELECT nom, adresse, telephone, telephone2, email, nif, rccm,
                    pied_facture, devise, site_web
             FROM parametres_societe WHERE id = 1",
            &[],
            |r| {
                Ok(serde_json::json!({
                    "nom":          r.get::<String>(0)?,
                    "adresse":      r.get::<Option<String>>(1)?,
                    "telephone":    r.get::<Option<String>>(2)?,
                    "telephone2":   r.get::<Option<String>>(3)?,
                    "email":        r.get::<Option<String>>(4)?,
                    "nif":          r.get::<Option<String>>(5)?,
                    "rccm":         r.get::<Option<String>>(6)?,
                    "pied_facture": r.get::<Option<String>>(7)?,
                    "devise":       r.get::<String>(8).unwrap_or_else(|_| "FCFA".to_string()),
                    "site_web":     r.get::<Option<String>>(9)?,
                }))
            },
        )
        .ok()
        .flatten()
        .unwrap_or_else(|| serde_json::json!({"nom":"Ma Société","devise":"FCFA"}));

    Ok(serde_json::json!({
        "piece":   piece,
        "lignes":  lignes,
        "societe": societe,
        "totaux": {
            "total_ht":       t.ht,
            "total_tva":      t.tva,
            "remise_globale": remise_g,
            "remise_montant": t.remise,
            "total_net":      t.net,
            "total_ttc":      total_ttc,
            "par_taux":       recap_par_taux(&t),
            "total_paye":     total_paye,
            "encaisse":       crate::coeur::calcul::acompte_verse(total_paye, eteint_par_retour, regle_par_avoir),
            "eteint_par_retour": eteint_par_retour,
            "regle_par_avoir": regle_par_avoir,
            "reste_du":       reste_du,
        }
    }))
}

pub fn lire_fiche_client_sur_base(
    base: &mut Base,
    client_id: String,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();

    let client = base
        .lire_une(
            // `statut` (PLAN-EQUIPE H-2, D34) : un prospect sans vente
            // encore, ou un client. Ajoute a la fin : rien de casse pour
            // qui lisait deja cette fiche sans ce champ.
            // D50 (10-13) : l'etape du prospect, le depart du client.
            "SELECT id, code, nom, telephone, adresse, nif, email, cree_le, statut,
                    etape_prospect, raison_sortie, parti_le
             FROM client WHERE id = ?1 AND dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone()],
            |r| {
                Ok(serde_json::json!({
                    "id":        r.get::<String>(0)?,
                    "code":      r.get::<String>(1)?,
                    "nom":       r.get::<String>(2)?,
                    "telephone": r.get::<Option<String>>(3)?,
                    "adresse":   r.get::<Option<String>>(4)?,
                    "nif":       r.get::<Option<String>>(5)?,
                    "email":     r.get::<Option<String>>(6)?,
                    "cree_le":   r.get::<String>(7)?,
                    "statut":    r.get::<String>(8)?,
                    "etape_prospect": r.get::<Option<String>>(9)?,
                    "raison_sortie":  r.get::<Option<String>>(10)?,
                    "parti_le":       r.get::<Option<String>>(11)?,
                }))
            },
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Client introuvable".to_string())?;

    let (ca_total, nb_ventes): (i64, i64) = base
        .lire_une(
            "SELECT
                CAST(COALESCE(SUM(
                  (SELECT COALESCE(SUM(prix_pratique * quantite), 0)
                   FROM ligne_vente WHERE vente_id = v.id)
                ), 0) AS BIGINT),
                COUNT(*)
             FROM vente v WHERE v.client_id = ?1 AND v.statut != 'annulee'
               AND v.dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone()],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
        )
        .map_err(|e| e.0)?
        .unwrap_or((0, 0));
    // Net de ce que le client a rendu — voir la version fenetre.
    let retours: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(rt.montant_credit), 0) AS BIGINT)
             FROM retour rt JOIN vente v ON v.id = rt.vente_id
             WHERE v.client_id = ?1 AND v.statut != 'annulee'
               AND rt.mode_resolution <> ?3
               AND rt.dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone(), crate::coeur::calcul::RETOUR_HORS_CA],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    let ca_total = crate::coeur::calcul::ca_net(ca_total, retours);

    // Ce qu'il doit : les creances que tous les ecrans lisent (I4).
    let encours = crate::creances::par_client(&crate::creances::ouvertes_sur(base)?).get(client_id.as_str()).copied().unwrap_or(0);

    let avoirs_total: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM avoir WHERE client_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    let nb_pieces: i64 = base
        .lire_une(
            "SELECT COUNT(*) FROM piece_commerciale
             WHERE tiers_id = ?1 AND tiers_type = 'client' AND dossier_id = ?2",
            &parametres![client_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    let derniere_vente: Option<String> = base
        .lire_une(
            "SELECT date_vente FROM vente
             WHERE client_id = ?1 AND dossier_id = ?2 ORDER BY date_vente DESC LIMIT 1",
            &parametres![client_id, dossier],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "client": client,
        "stats": {
            "ca_total":       ca_total,
            "nb_ventes":      nb_ventes,
            "encours":        encours,
            "avoirs_total":   avoirs_total,
            "nb_pieces":      nb_pieces,
            "derniere_vente": derniere_vente,
        }
    }))
}

pub fn lire_piece_de_vente_sur_base(
    base: &mut Base,
    vente_id: String,
) -> Result<Option<String>, String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        "SELECT piece_id FROM vente WHERE id = ?1 AND dossier_id = ?2",
        &parametres![vente_id, dossier],
        |r| r.get::<Option<String>>(0),
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Vente introuvable".to_string())
}

pub fn lire_vente_de_piece_sur_base(
    base: &mut Base,
    piece_id: String,
) -> Result<Option<String>, String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        "SELECT id FROM vente WHERE piece_id = ?1 AND dossier_id = ?2 LIMIT 1",
        &parametres![piece_id, dossier],
        |r| r.get::<String>(0),
    )
    .map_err(|e| e.0)
}

// ---------------------------------------------------------------------
//  Annuler une facture par avoir
// ---------------------------------------------------------------------

pub fn annuler_facture_par_avoir_sur_base(
    base: &mut Base,
    piece_id: String,
    mode_remboursement: Option<String>,
    moyen: Option<String>,
    motif: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let src = lire_en_tete(base, &piece_id)?;

    if src.type_piece != "facture" {
        return Err("Seule une facture client s'annule par avoir".to_string());
    }
    if src.statut == "annule" {
        return Err("Facture déjà annulée".to_string());
    }
    let client_id = src.tiers_id.clone();
    let numero_src = src.numero.clone();

    // La vente liee porte les effets.
    let vente: Option<(String, String)> = base
        .lire_une(
            "SELECT id, depot_id FROM vente WHERE piece_id = ?1 AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
        )
        .map_err(|e| e.0)?;

    let now = maintenant_iso();
    let auteur = id_utilisateur_courant_sur(base);
    let rembourse = mode_remboursement.as_deref() != Some("avoir");

    let mut tx = base.transaction().map_err(|e| e.0)?;

    let numero_avoir = reserver_numero_sur(&mut tx, "avoir_client")?;
    let avoir_piece_id = uuid::Uuid::new_v4().to_string();
    let mut total_avoir: i64 = 0;
    // Ce qui revient au client, en argent et en avoir.
    let (mut en_argent, mut en_avoir): (i64, i64) = (0, 0);

    // ---- 1. Piece AVC, copie des lignes. Toujours 'paye' : une AVC
    // d'annulation est close des son emission (D44).
    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          piece_origine_id, auteur_id, date_piece, remise_globale, note,
          cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,'avoir_client',?2,'paye','client',?3,?4,?5,?6,0.0,?7,?8,?9,'annulation',?10)",
        &parametres![
            avoir_piece_id.clone(),
            numero_avoir.clone(),
            client_id.clone(),
            piece_id.clone(),
            auteur.clone(),
            now.clone(),
            motif
                .clone()
                .unwrap_or_else(|| format!("Annulation de {}", numero_src)),
            now.clone(),
            now.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    let lignes = lire_lignes_raw_sur(&mut tx, &piece_id)?;
    inserer_lignes_raw_sur(&mut tx, &avoir_piece_id, &lignes, &now)?;
    crate::documents::recopier_colonnes_piece_sur(&mut tx, &piece_id, &avoir_piece_id)?;

    // ---- 2. Defaire les effets de la vente.
    if let Some((vente_id, depot_id)) = vente {
        total_avoir = tx
            .lire_une(
                "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS BIGINT)
                 FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
                &parametres![vente_id.clone(), dossier.clone()],
                |r| r.get::<i64>(0),
            )
            .map_err(|e| e.0)?
            .unwrap_or(0);

        // Lu AVANT de remettre le stock : ce qui revient vaut ce que les
        // retours n'ont pas deja ramene, et ne se rend qu'une fois (B11).
        let argent = crate::retours::versements_sur(&mut tx, &vente_id)?;
        let mut credit: i64 = 0;

        // Reintegration du stock, ligne par ligne, dans le depot de la
        // LIGNE : une vente repartie rend a chaque magasin sa part.
        let l: Vec<(String, String, f64, f64, String, i64)> = tx
            .lire_plusieurs(
                "SELECT lv.id, lv.article_id, lv.quantite, COALESCE(u.facteur, 1.0),
                        COALESCE(lv.depot_source_id, ?2), lv.prix_pratique
                 FROM ligne_vente lv
                 LEFT JOIN unite_vente u ON u.id = lv.unite_vente_id
                 WHERE lv.vente_id = ?1 AND lv.dossier_id = ?3",
                &parametres![vente_id.clone(), depot_id, dossier.clone()],
                |r| {
                    Ok((
                        r.get::<String>(0)?,
                        r.get::<String>(1)?,
                        r.get::<f64>(2)?,
                        r.get::<f64>(3)?,
                        r.get::<String>(4)?,
                        r.get::<i64>(5)?,
                    ))
                },
            )
            .map_err(|e| e.0)?;

        for (ligne_id, art, qte, facteur, depot_ligne, prix) in l {
            // Ce qui est deja revenu par un retour ne revient pas deux
            // fois.
            let deja: f64 = tx
                .lire_une(
                    "SELECT CAST(COALESCE(SUM(quantite), 0) AS DOUBLE PRECISION) FROM retour
                     WHERE vente_id = ?1 AND dossier_id = ?4
                       AND (ligne_vente_id = ?2
                            OR (ligne_vente_id IS NULL AND article_id = ?3))",
                    &parametres![vente_id.clone(), ligne_id, art.clone(), dossier.clone()],
                    |r| r.get::<f64>(0),
                )
                .map_err(|e| e.0)?
                .unwrap_or(0.0);

            credit += (prix as f64 * (qte - deja).max(0.0)).round() as i64;
            let base_qte = (qte - deja).max(0.0) * facteur;
            if base_qte <= 0.0 {
                continue;
            }

            // Le declencheur `stock_suit_les_mouvements` tient le
            // compteur a jour.
            tx.executer(
                "INSERT INTO mouvement_stock
                 (id, article_id, depot_id, type_mouvement, quantite_delta,
                  operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,?3,'retour',?4,?5,?6,?7,?8,?9,'annulation',?10)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    art,
                    depot_ligne,
                    base_qte,
                    avoir_piece_id.clone(),
                    auteur.clone(),
                    now.clone(),
                    now.clone(),
                    auteur.clone(),
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }

        tx.executer(
            "UPDATE vente SET statut = 'annulee', modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
            &parametres![now.clone(), vente_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;

        // ---- 3. Ce que le client a verse lui revient : l'argent en
        // argent (ou en avoir s'il prefere), l'avoir en avoir (D15).
        let (especes, avoir) = argent.rendre(credit);
        (en_argent, en_avoir) = if rembourse { (especes, avoir) } else { (0, especes + avoir) };
        {
            if en_argent > 0 {
                let m = moyen.as_deref().unwrap_or("especes");
                let sid = crate::caisses::exiger_sur(&mut tx, None).map_err(|_| {
                    "Aucune session de caisse ouverte — impossible de rembourser \
                     l'acompte. Ouvrir la caisse, ou choisir un avoir client."
                        .to_string()
                })?;
                tx.executer(
                    "INSERT INTO mouvement_caisse
                     (id, session_id, sens, moyen, montant, motif, libelle,
                      operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                     VALUES (?1,?2,'sortie',?3,?4,'remboursement',?5,?6,?7,?8,?9,'app',?10)",
                    &parametres![
                        uuid::Uuid::new_v4().to_string(),
                        sid,
                        m,
                        en_argent,
                        format!("Annulation {}", numero_src),
                        avoir_piece_id.clone(),
                        now.clone(),
                        now.clone(),
                        auteur.clone(),
                        dossier.clone()
                    ],
                )
                .map_err(|e| e.0)?;
            }
            if en_avoir > 0 {
                // Credit conserve, sans `piece_id` (D44).
                tx.executer(
                    "INSERT INTO avoir
                     (id, client_id, montant, statut, cree_le, origine, dossier_id)
                     VALUES (?1,?2,?3,'ouvert',?4,'annulation',?5)",
                    &parametres![
                        uuid::Uuid::new_v4().to_string(),
                        client_id.clone(),
                        en_avoir,
                        now.clone(),
                        dossier.clone()
                    ],
                )
                .map_err(|e| e.0)?;
            }
        }
    }

    let acompte = en_argent + en_avoir;

    // ---- 4. Marquer la facture.
    tx.executer(
        "UPDATE piece_commerciale
         SET statut = 'annule', note = ?1, modifie_le = ?2
         WHERE id = ?3 AND dossier_id = ?4",
        &parametres![
            format!("Annulée par avoir {}", numero_avoir),
            now.clone(),
            piece_id.clone(),
            dossier
        ],
    )
    .map_err(|e| e.0)?;

    journaliser(
        &mut tx,
        "facture_annulee_par_avoir",
        "piece_commerciale",
        &piece_id,
        &auteur,
        format!(
            r#"{{"avoir":"{}","acompte":{},"rembourse":{}}}"#,
            numero_avoir, acompte, rembourse
        ),
        &now,
    );

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "numero_avoir": numero_avoir,
        "piece_id":     avoir_piece_id,
        "total":        total_avoir,
        "acompte":      acompte,
        "rembourse":    rembourse,
    }))
}
