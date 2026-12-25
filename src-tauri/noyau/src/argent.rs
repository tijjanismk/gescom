//! Le domaine argent : la vente, la facture, la numérotation.
//!
//! ## Pourquoi ce code a déménagé sans être récrit
//!
//! `creer_vente` et `valider_facture` sont les deux endroits où le
//! stock sort et où l'argent entre. Les récrire pour les porter vers le
//! serveur, même fidèlement en apparence, c'est exactement ce qui coûte
//! ses livres à un commerçant. Le texte a donc été coupé et collé tel
//! quel ; seuls les préfixes de chemin ont changé.
//!
//! Le filet : les 26 scénarios de `tests_multi_depot` jouent ces
//! fonctions sur une base en mémoire et vérifient ce que le SQL fait
//! réellement — vente répartie, découvert constaté, dépôt de sortie,
//! annulation par avoir. Ils continuent de les appeler à travers les
//! façades restées dans `commandes/`.
//!
//! ## Ce qui reste dehors
//!
//! Les commandes Tauri elles-mêmes. Une `#[tauri::command]` ne peut pas
//! vivre ici — le noyau ne connaît pas Tauri, et c'est ce qui permet au
//! serveur de le lier sans embarquer une fenêtre.

use rusqlite::Connection;

use crate::utils::maintenant_iso;

/// L'auteur des ecritures. Sur le serveur : l'utilisateur de la
/// session (`auteur::poser`). Ailleurs : le premier compte actif,
/// comme avant (D26).
pub fn id_utilisateur_courant_pub(conn: &Connection) -> String {
    if let Some(id) = crate::auteur::courant() {
        return id;
    }
    conn.query_row(
        "SELECT id FROM utilisateur WHERE actif = 1 LIMIT 1",
        [], |row| row.get(0),
    ).unwrap_or_else(|_| "system".to_string())
}

/// Le role ne sert plus qu'au repli hors serveur : la session dit QUI
/// agit, le role ne designe que le premier venu (D26).
pub fn id_utilisateur_par_role(conn: &Connection, role: &str) -> String {
    if let Some(id) = crate::auteur::courant() {
        return id;
    }
    conn.query_row(
        "SELECT u.id FROM utilisateur u
         JOIN role r ON r.id = u.role_id
         WHERE r.nom = ?1 AND u.actif = 1 LIMIT 1",
        rusqlite::params![role],
        |row| row.get(0),
    ).unwrap_or_else(|_| id_utilisateur_courant_pub(conn))
}

/// Reserve le prochain numero d'une serie, et le rend.
///
/// **Ceci ecrit en base.** Ce n'etait pas le cas avant : on lisait le
/// plus grand numero deja emis. Deux ventes qui lisaient ce maximum
/// avant que l'autre n'ait ecrit sa piece repartaient avec le meme
/// numero, et la seconde se heurtait a la contrainte UNIQUE — au
/// comptoir, un client qui attend et une facture qui refuse.
///
/// Le compteur, lui, s'incremente en ecriture : SQLite serialise les
/// deux demandes, chacune repart avec le sien.
///
/// Corollaire : **appeler cette fonction consomme un numero**. Elle
/// n'est pas un apercu. Si la transaction qui suit echoue, le numero
/// reste consomme et la serie a un trou — c'est le prix a payer, et il
/// vaut mieux qu'un doublon. Pour que le trou n'existe pas, appeler
/// depuis l'interieur de la transaction : le retour arriere annule
/// aussi l'increment.
pub fn reserver_numero(
    conn: &rusqlite::Connection,
    type_piece: &str,
) -> Result<String, String> {
    let annee = chrono::Local::now().format("%Y").to_string();
    // `prefixe_de` et non une seconde table de prefixes : cette
    // fonction en portait une copie, et le commentaire de `prefixe_de`
    // annoncait deja le risque. Deux tables finissent toujours par
    // diverger, et un prefixe qui change d'un seul cote donne deux
    // series pour le meme type de piece — jusqu'a ce que la contrainte
    // UNIQUE bloque une vente au comptoir.
    let prefix = prefixe_de(type_piece);
    let cle = format!("{prefix}-{annee}");
    let rang = suivant(conn, &cle)?;
    Ok(format!("{prefix}-{annee}-{rang:05}"))
}

/// Le prochain rang d'un compteur, reserve pour l'appelant.
///
/// Un seul ordre SQL : l'increment et sa lecture ne peuvent pas etre
/// separes par une autre connexion. Les faire en deux temps —
/// `UPDATE` puis `SELECT` — rouvrirait exactement la fenetre qu'on
/// vient de fermer.
pub fn suivant(conn: &rusqlite::Connection, cle: &str) -> Result<i64, String> {
    // Ce chemin est celui de l'application, qui ne connait qu'un
    // dossier. Le prefixe est pose ICI et non chez l'appelant : il y a
    // quatre appelants — pieces, transferts, code-barre, fournisseurs —
    // et un seul qui oublierait suffirait a melanger deux suites.
    let cle = crate::dossiers::cle_compteur(crate::dossiers::DOSSIER_DEFAUT, cle);
    let cle = cle.as_str();
    conn.query_row(
        "INSERT INTO compteur_piece (cle, dernier) VALUES (?1, 1)
         ON CONFLICT(cle) DO UPDATE SET dernier = dernier + 1
         RETURNING dernier",
        rusqlite::params![cle],
        |r| r.get(0),
    )
    .map_err(|e| format!("Numérotation impossible ({cle}) : {e}"))
}

#[derive(serde::Deserialize)]
pub struct ParamsLigneInput {
    pub article_id: String,
    pub unite_vente_id: String,
    pub depot_source_id: String,
    pub source_approvisionnement: String,
    pub quantite: f64,
    pub facteur: f64,
    pub prix_reference: i64,
    pub prix_pratique: i64,
    pub taux_tva: Option<f64>,
    /// Vente au-dela du stock disponible. Le POS calcule le drapeau et
    /// l'affiche en orange, mais il n'etait pas transmis : la colonne
    /// `ligne_vente.vente_a_decouvert` existait depuis l'origine et
    /// restait a 0 partout. Sans elle, impossible de compter les ventes
    /// a decouvert apres coup.
    pub a_decouvert: Option<bool>,
}

/// La date que porteront la vente et son paiement, et le libelle du
/// mouvement de caisse quand la vente est antidatee.
///
/// Seul le JOUR se saisit ; on garde l'heure de la saisie pour que deux
/// ventes du meme jour restent dans leur ordre. Sans date : aujourd'hui,
/// et pas de libelle — la caisse n'a rien de special a dire.
pub(crate) fn date_de_l_affaire(now: &str, date_vente: Option<&str>) -> Result<(String, Option<String>), String> {
    date_saisie(now, date_vente, "Vente")
}

/// Meme chose pour un reglement : le libelle de caisse dit « Reglement
/// du 03/09 ».
pub(crate) fn date_du_reglement(now: &str, date: Option<&str>) -> Result<(String, Option<String>), String> {
    date_saisie(now, date, "Règlement")
}

/// Et pour une reception de marchandise : « Reception du 03/09 ».
pub(crate) fn date_de_la_reception(now: &str, date: Option<&str>) -> Result<(String, Option<String>), String> {
    date_saisie(now, date, "Réception")
}

/// Et pour une piece creee a la main (devis, commande, BL, facture,
/// avoir, BC, BR, FAF) : aucun mouvement de caisse ou de stock ne part
/// d'ici (ils suivent leur propre geste, plus tard), seule la date de
/// la piece elle-meme peut reculer.
pub(crate) fn date_de_la_piece(now: &str, date: Option<&str>) -> Result<(String, Option<String>), String> {
    date_saisie(now, date, "Pièce")
}

fn date_saisie(now: &str, date: Option<&str>, geste: &str) -> Result<(String, Option<String>), String> {
    let Some(d) = date.filter(|d| !d.trim().is_empty()) else {
        return Ok((now.to_string(), None));
    };
    let jour = crate::coeur::dates::verifier_date_saisie_maintenant(d)?;
    let heure = now.get(10..).unwrap_or("T00:00:00");
    let date_affaire = format!("{}{}", jour.format("%Y-%m-%d"), heure);
    let libelle = if crate::coeur::dates::est_antidatee(d, chrono::Local::now().date_naive()) {
        Some(format!("{geste} du {}", jour.format("%d/%m")))
    } else {
        None
    };
    Ok((date_affaire, libelle))
}

/// Une vente sans ligne, a quantite negative ou a prix negatif ne
/// s'ecrit pas (D27) : le sens du stock est porte par le geste.
fn verifier_lignes_de_vente(lignes: &[ParamsLigneInput]) -> Result<(), String> {
    if lignes.is_empty() {
        return Err("Une vente sans ligne ne s'enregistre pas.".to_string());
    }
    for l in lignes {
        crate::coeur::saisie::verifier_ligne(l.quantite, l.facteur, l.prix_pratique)?;
        if l.prix_reference < 0 {
            return Err(format!("Prix de référence négatif refusé ({} F).", l.prix_reference));
        }
    }
    Ok(())
}

/// Ce qu'une validation de facture (client ou fournisseur) dit du
/// reglement : le mode, le moyen quand de l'argent passe, l'acompte (A2,
/// B7). Commun aux deux cotes et aux deux versions.
pub(crate) fn juger_validation(
    mode_reglement: &str,
    mode_paiement: Option<&str>,
    acompte: Option<i64>,
    total: i64,
) -> Result<(), String> {
    use crate::coeur::saisie::{verifier_acompte, verifier_mode_reglement, verifier_moyen};
    verifier_mode_reglement(mode_reglement)?;
    if mode_reglement == "credit" {
        verifier_acompte(acompte.unwrap_or(0), total)?;
    }
    if mode_reglement == "comptant" || acompte.unwrap_or(0) > 0 {
        verifier_moyen(mode_paiement)?;
    }
    Ok(())
}

/// La facture qu'un reglement vise est bien une facture ouverte de CE
/// fournisseur (A10) : le reglement de l'un se posait sur la dette de
/// l'autre.
fn juger_piece_reglee(trouvee: Option<(String, String, String)>, fournisseur_id: &str) -> Result<(), String> {
    match trouvee {
        Some((genre, statut, tiers)) => {
            if genre != "facture_fournisseur" || tiers != fournisseur_id {
                return Err("Cette facture n'est pas de ce fournisseur.".to_string());
            }
            if matches!(statut.as_str(), "brouillon" | "annule") {
                return Err("Cette facture n'est pas une dette (brouillon ou annulée).".to_string());
            }
            Ok(())
        }
        None => Err("Facture introuvable.".to_string()),
    }
}

pub fn creer_vente_sur(
    conn: &mut rusqlite::Connection,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
) -> Result<serde_json::Value, String> {
    creer_vente_datee_sur(
        conn, client_id, depot_id, mode_reglement, lignes, utilisateur_role,
        montant_paye, mode_paiement, avoir_montant, None,
    )
}

/// Meme vente, avec la date de l'affaire — voir `creer_vente_datee_sur_base`
/// pour la regle des deux dates.
#[allow(clippy::too_many_arguments)]
pub fn creer_vente_datee_sur(
    conn: &mut rusqlite::Connection,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
    date_vente: Option<String>,
) -> Result<serde_json::Value, String> {
    creer_vente_avec_cle_sur(
        conn, None, client_id, depot_id, mode_reglement, lignes, utilisateur_role,
        montant_paye, mode_paiement, avoir_montant, date_vente,
    )
}

/// La meme, avec la cle tiree par l'ecran — voir
/// `creer_vente_avec_cle_sur_base`.
#[allow(clippy::too_many_arguments)]
pub fn creer_vente_avec_cle_sur(
    conn: &mut rusqlite::Connection,
    cle: Option<String>,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
    date_vente: Option<String>,
) -> Result<serde_json::Value, String> {
    let cle = lire_cle(cle)?;
    if let Some(c) = &cle {
        if let Some(deja) = vente_deja_enregistree(conn, c, &client_id)? {
            return Ok(deja);
        }
    }
    let vente_id = cle.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    match ecrire_vente(
        conn, vente_id.clone(), client_id.clone(), depot_id, mode_reglement, lignes, utilisateur_role,
        montant_paye, mode_paiement, avoir_montant, date_vente,
    )? {
        Some(r) => Ok(r),
        None => vente_deja_enregistree(conn, &vente_id, &client_id)?.ok_or_else(|| CLE_PRISE.to_string()),
    }
}

/// Une vente deja ecrite sous cette cle, vue par la fenetre.
fn vente_deja_enregistree(
    conn: &rusqlite::Connection,
    vente_id: &str,
    client_demande: &str,
) -> Result<Option<serde_json::Value>, String> {
    use rusqlite::OptionalExtension;
    let vente: Option<(String, String)> = conn
        .query_row(
            "SELECT v.client_id, COALESCE(v.client_code, c.code)
             FROM vente v JOIN client c ON c.id = v.client_id WHERE v.id = ?1",
            rusqlite::params![vente_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((client_id, code)) = vente else { return Ok(None) };
    let mut st = conn
        .prepare("SELECT prix_pratique, quantite FROM ligne_vente WHERE vente_id = ?1")
        .map_err(|e| e.to_string())?;
    let lignes: Vec<(i64, f64)> = st
        .query_map(rusqlite::params![vente_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .and_then(|l| l.collect())
        .map_err(|e| e.to_string())?;
    let regle: i64 = conn
        .query_row(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS INTEGER) FROM paiement p JOIN vente v ON v.id = p.vente_id
             WHERE v.id = ?1 AND p.cree_le = v.cree_le",
            rusqlite::params![vente_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(Some(reponse_du_rejeu(vente_id, client_demande, client_id, code, &lignes, regle)))
}

/// L'ecriture de la vente. `None` : cette cle porte deja une vente, rien
/// ne s'est ecrit.
#[allow(clippy::too_many_arguments)]
fn ecrire_vente(
    conn: &mut rusqlite::Connection,
    vente_id: String,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
    date_vente: Option<String>,
) -> Result<Option<serde_json::Value>, String> {
    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur_id = id_utilisateur_par_role(&conn, role);
    let now = maintenant_iso();
    let (date_affaire, libelle_caisse) = date_de_l_affaire(&now, date_vente.as_deref())?;

    let client_generique = crate::utils::est_client_generique(&conn, &client_id);

    // D27 — la saisie se juge ici, pas a l'ecran : la commande
    // s'appelle aussi sans lui.
    crate::coeur::saisie::verifier_mode_reglement(&mode_reglement)?;
    verifier_lignes_de_vente(&lignes)?;
    // Facteur et prix de reference RELUS en base : ceux du poste ne se
    // croient pas. La remise se juge sur eux.
    let mut lignes = lignes;
    crate::unites::relire_vente(conn, &mut lignes)?;
    crate::plafonds::exiger_remises(conn, &lignes.iter().map(|l| (l.prix_reference, l.prix_pratique)).collect::<Vec<_>>())?;
    if montant_paye.unwrap_or(0) > 0 {
        crate::coeur::saisie::verifier_mode_encaissement(mode_paiement.as_deref().unwrap_or("especes"))?;
    }

    // Un encaissement reel exige une caisse ouverte : sans session,
    // l'argent entre dans le tiroir sans `mouvement_caisse`, et la
    // cloture du soir affiche un excedent inexplicable. Verifie AVANT
    // la transaction, comme les autres refus.
    if montant_paye.unwrap_or(0) > 0 {
        crate::utils::exiger_session_caisse(&conn)?;
    }

    // D40 — refus AVANT d'ouvrir la transaction : rien a defaire.
    if mode_reglement == "credit" && client_generique {
        return Err("Pas de crédit pour un client comptant. \
                    Créer ou sélectionner le client d'abord.".to_string());
    }
    // D35 — un client de passage paie en entier, a la vente.
    if client_generique {
        crate::coeur::saisie::verifier_vente_passage(
            &mode_reglement, total_des_lignes(&lignes), montant_paye.unwrap_or(0))?;
    }
    let le_comptant = client_generique && crate::passage::est_le_comptant(conn, &client_id);

    let tx = conn.transaction().map_err(|e| e.to_string())?;

    // D35 — la fiche de passage d'une vente au « Comptant », dans la
    // transaction (voir creer_vente_datee_sur_base).
    let (client_id, code_client) = if le_comptant {
        let (id, code) = crate::passage::creer_fiche(&tx, &now, &auteur_id)?;
        (id, Some(code))
    } else {
        (client_id, None)
    };

    let ecrites = tx.execute(
        "INSERT INTO vente
         (id, client_id, depot_id, mode_reglement, auteur_id, statut,
          date_vente, cree_le, modifie_le, cree_par, modifie_par, origine)
         VALUES (?1,?2,?3,?4,?5,'creance_ouverte',?6,?7,?8,?9,?10,'app')
         ON CONFLICT (id) DO NOTHING",
        rusqlite::params![vente_id, client_id, depot_id, mode_reglement,
                          auteur_id, date_affaire, now, now, auteur_id, auteur_id],
    ).map_err(|e| e.to_string())?;
    if ecrites == 0 {
        return Ok(None); // la transaction se defait, fiche de passage comprise
    }

    let mut total: i64 = 0;

    for ligne in &lignes {
        let ligne_id = uuid::Uuid::new_v4().to_string();
        let montant = (ligne.prix_pratique as f64 * ligne.quantite).round() as i64;
        let taux_tva = ligne.taux_tva.unwrap_or(0.0);
        // TVA incluse dans le prix TTC — extraction : montant × taux / (1 + taux)
        let montant_tva = if taux_tva > 0.0 {
            (montant as f64 * taux_tva / (1.0 + taux_tva)).round() as i64
        } else { 0 };
        total += montant;

        // Decouvert : recalcule ICI, dans la transaction, jamais pris
        // du POS.
        //
        // Le drapeau arrivait de l'ecran, ou il est calcule sur le
        // stock lu au chargement (`lire_articles_avec_unites`). Entre
        // ce chargement et la vente, quelqu'un d'autre a pu vendre le
        // dernier sac — au comptoir a cote, ou depuis une autre
        // caisse. L'ecran affiche encore 1, le caissier vend, et la
        // ligne s'ecrit `vente_a_decouvert = 0` pendant que le stock
        // passe a -1 : le decouvert devient INVISIBLE, donc jamais
        // regularise. C'est le seul defaut qui compte ici — pas la
        // vente elle-meme, qu'on accepte.
        //
        // `valider_facture_sur` procede deja ainsi (pieces.rs). Le
        // POS etait la derniere voie a faire confiance au client.
        let qte_base = ligne.quantite * ligne.facteur;
        let dispo: f64 = tx.query_row(
            "SELECT COALESCE(quantite, 0) FROM stock_depot
             WHERE article_id = ?1 AND depot_id = ?2",
            rusqlite::params![ligne.article_id, ligne.depot_source_id],
            |r| r.get(0),
        ).unwrap_or(0.0);
        // Le drapeau du POS reste un OU : il porte le cas de la vente
        // repartie, ou le manque est impute a un depot dont la ligne
        // n'est pas celle qu'on lit ici.
        // D36 : un article qui ne suit pas son stock n'est jamais a decouvert.
        let a_decouvert = (crate::coeur::stock::est_a_decouvert(dispo, qte_base)
            || ligne.a_decouvert.unwrap_or(false))
            && crate::suivi_stock::est_suivi(&tx, &ligne.article_id);

        tx.execute(
            "INSERT INTO ligne_vente
             (id, vente_id, article_id, unite_vente_id, depot_source_id,
              source_approvisionnement, quantite, prix_reference, prix_pratique,
              taux_tva, montant_tva, vente_a_decouvert, cree_le, origine)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'app')",
            rusqlite::params![
                ligne_id, vente_id, ligne.article_id, ligne.unite_vente_id,
                ligne.depot_source_id, ligne.source_approvisionnement,
                ligne.quantite, ligne.prix_reference, ligne.prix_pratique,
                taux_tva, montant_tva,
                a_decouvert as i64,
                now
            ],
        ).map_err(|e| e.to_string())?;

        // Décrément stock
        // Le stock suit desormais son mouvement : le declencheur
        // `stock_suit_les_mouvements` met le compteur a jour dans la meme
        // transaction. L'ecrire ici le compterait deux fois.

        tx.execute(
            "INSERT INTO mouvement_stock
             (id, article_id, depot_id, type_mouvement, quantite_delta,
              operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine)
             VALUES (?1,?2,?3,'vente',?4,?5,?6,?7,?8,?9,'app')",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                ligne.article_id, ligne.depot_source_id, -qte_base,
                vente_id, auteur_id, now, now, auteur_id
            ],
        ).map_err(|e| e.to_string())?;

        // §7 — Tracer la remise
        if ligne.prix_pratique < ligne.prix_reference {
            tx.execute(
                "INSERT INTO journal
                 (id, type_evenement, entite_type, entite_id, auteur_id,
                  ancien_valeur, nouveau_valeur, origine, date_evenement)
                 VALUES (?1,'remise_accordee','ligne_vente',?2,?3,?4,?5,'app',?6)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), ligne_id, auteur_id,
                    ligne.prix_reference.to_string(),
                    ligne.prix_pratique.to_string(), now
                ],
            ).ok();
        }
    }

    // =================================================================
    //  Reglement — DANS la transaction.
    //  Auparavant le front enchainait creer_vente / appliquer_avoir_vente /
    //  enregistrer_paiement en appels separes : une coupure au milieu
    //  laissait le stock sorti et la vente en creance ouverte alors que
    //  le client avait paye.
    // =================================================================
    let mut total_regle: i64 = 0;

    // ---- Avoirs (du plus ancien au plus recent) ----
    // Pot commun `client0000` : le premier passant venu raflerait le
    // credit d'un autre. Le POS le bloque deja (Ventes.tsx), mais la
    // commande est appelable directement.
    let avoir_demande = if client_generique {
        0
    } else {
        avoir_montant.unwrap_or(0).min(total)
    };
    if avoir_demande > 0 {
        let avoirs: Vec<(String, i64, Option<String>)> = {
            let mut st = tx.prepare(
                "SELECT id, montant, piece_id FROM avoir
                 WHERE client_id = ?1 AND statut = 'ouvert'
                 ORDER BY cree_le ASC"
            ).map_err(|e| e.to_string())?;
            let v = st.query_map(rusqlite::params![client_id], |r| {
                Ok((r.get::<_,String>(0)?, r.get::<_,i64>(1)?,
                    r.get::<_,Option<String>>(2)?))
            }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
            v
        };

        let mut reste = avoir_demande;
        for (avoir_id, montant_avoir, piece_avoir) in avoirs {
            if reste <= 0 { break; }
            tx.execute(
                "UPDATE avoir SET statut = 'consomme', vente_utilisation_id = ?1
                 WHERE id = ?2",
                rusqlite::params![vente_id, avoir_id],
            ).map_err(|e| e.to_string())?;

            if montant_avoir > reste {
                // Solde non consomme : nouvel avoir ouvert.
                tx.execute(
                    // `piece_id` herite : l'AVC d'origine continue
                    // d'afficher le credit restant (bug #8).
                    "INSERT INTO avoir
                     (id, client_id, piece_id, montant, statut, cree_le, origine)
                     VALUES (?1,?2,?3,?4,'ouvert',?5,'avoir_solde')",
                    rusqlite::params![
                        uuid::Uuid::new_v4().to_string(),
                        client_id, piece_avoir, montant_avoir - reste, now
                    ],
                ).map_err(|e| e.to_string())?;
                total_regle += reste;
                reste = 0;
            } else {
                total_regle += montant_avoir;
                reste -= montant_avoir;
            }
        }

        if total_regle > 0 {
            tx.execute(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement, auteur_id,
                  cree_le, cree_par, origine)
                 VALUES (?1,?2,?3,'avoir',?4,?5,?6,?7,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    vente_id, total_regle, now, auteur_id, now, auteur_id
                ],
            ).map_err(|e| e.to_string())?;
        }
    }

    // ---- Encaissement ----
    let mode_p = mode_paiement.as_deref().unwrap_or("especes");
    let a_encaisser = montant_paye.unwrap_or(0).min(total - total_regle).max(0);
    if a_encaisser > 0 {
        tx.execute(
            "INSERT INTO paiement
             (id, vente_id, montant, mode, date_paiement, auteur_id,
              cree_le, cree_par, origine)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app')",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                vente_id, a_encaisser, mode_p, date_affaire, auteur_id, now, auteur_id
            ],
        ).map_err(|e| e.to_string())?;
        total_regle += a_encaisser;

        // Caisse — uniquement les reglements reels, jamais les avoirs.
        let session: Option<String> = tx.query_row(
            "SELECT id FROM session_caisse WHERE statut = 'ouverte' LIMIT 1",
            [], |r| r.get(0),
        ).ok();
        if let Some(sid) = session {
            tx.execute(
                // `date_mouvement` = maintenant, jamais la date de la
                // vente : l'argent entre dans le tiroir a cet instant.
                "INSERT INTO mouvement_caisse
                 (id, session_id, sens, moyen, montant, motif, libelle,
                  operation_id, date_mouvement, cree_le, cree_par, origine)
                 VALUES (?1,?2,'entree',?3,?4,'vente',?9,?5,?6,?7,?8,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    sid, mode_p, a_encaisser, vente_id, now, now, auteur_id,
                    libelle_caisse
                ],
            ).map_err(|e| e.to_string())?;
        }
    }
    crate::plafonds::exiger_credit(&tx, crate::coeur::calcul::reste_exigible(total, total_regle))?;

    // ---- Statut final ----
    let statut = if total_regle >= total { "payee" }
                 else if total_regle > 0  { "partiellement_payee" }
                 else                     { "creance_ouverte" };
    tx.execute(
        "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3",
        rusqlite::params![statut, now, vente_id],
    ).map_err(|e| e.to_string())?;
    // D41 : un encaissement a 5 F pres solde la vente des maintenant.
    let statut = if crate::creances::solder_residu(&tx, &vente_id, &auteur_id, &now)? > 0 {
        "payee"
    } else {
        statut
    };

    // PLAN-EQUIPE, H-2 (D34) : un prospect devient client tout seul a
    // sa premiere vente. Un prospect ne peut naitre que par Équipe
    // (D29, cote serveur), mais la meme base SQLite peut aussi s'ouvrir
    // ici directement : la meme regle vaut des deux cotes.
    prospect_devient_client(&tx, &client_id, &now)?;

    // La table `facture` legacy n'est PLUS alimentee : piece_commerciale
    // est le referentiel unique des documents. La facture POS est creee
    // juste apres par creer_facture_depuis_vente (numero FAC-).
    // Avant, chaque vente portait deux numeros : GESCOM- et FAC-.

    // Journal vente
    tx.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'vente_creee','vente',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(), vente_id, auteur_id,
            format!(r#"{{"total":{},"regle":{}}}"#, total, total_regle), now
        ],
    ).ok();

    tx.commit().map_err(|e| e.to_string())?;

    Ok(Some(serde_json::json!({
        "vente_id":       vente_id,
        "total":          total,
        "total_regle":    total_regle,
        "reste":          total - total_regle,
        "statut":         statut,
        "client_id":      client_id,
        "client_code":    code_client,
    })))
}

pub fn lire_lignes_raw(
    conn: &rusqlite::Connection,
    piece_id: &str,
) -> Result<Vec<(String, String, f64, i64, f64, f64)>, String> {
    let mut stmt = conn.prepare(
        "SELECT article_id, unite_vente_id, quantite, prix_unitaire,
                remise_pct, taux_tva
         FROM ligne_piece WHERE piece_id = ?1"
    ).map_err(|e| e.to_string())?;

    let x = stmt.query_map(rusqlite::params![piece_id], |row| {
        Ok((
            row.get::<_,String>(0)?, row.get::<_,String>(1)?,
            row.get::<_,f64>(2)?,   row.get::<_,i64>(3)?,
            row.get::<_,f64>(4)?,   row.get::<_,f64>(5)?,
        ))
    }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
    Ok(x)
}

/// Un prospect (PLAN-EQUIPE H-2, D34) devient client a sa premiere
/// vente, quel que soit le chemin de la vente (comptoir ou facture
/// validee). Sans effet sur un client deja 'client'. L'erreur se
/// propage : c'est une regle, pas une ecriture facultative (ALERTES :
/// sur PostgreSQL une erreur avalee avorte toute la transaction).
///
/// D50 (points 12 et 14) : la bascule date `devenu_client_le` ; un
/// client « parti » qui rachete redevient actif (`parti_le` vide,
/// `revenu_le` date). Une etape « abandonne » ne bloque rien.
fn prospect_devient_client(tx: &rusqlite::Connection, client_id: &str, now: &str) -> Result<(), String> {
    tx.execute(
        "UPDATE client SET statut = 'client', devenu_client_le = ?1, raison_sortie = NULL, modifie_le = ?1
         WHERE id = ?2 AND statut = 'prospect'",
        rusqlite::params![now, client_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE client SET parti_le = NULL, raison_sortie = NULL, revenu_le = ?1, modifie_le = ?1
         WHERE id = ?2 AND parti_le IS NOT NULL",
        rusqlite::params![now, client_id],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn valider_facture_sur(
    conn: &mut rusqlite::Connection,
    piece_id: String,
    mode_reglement: String,
    mode_paiement: Option<String>,
    acompte: Option<i64>,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    // Vérifier que c'est bien une facture brouillon
    let (client_id, type_p, statut, remise_g, depot_id_opt, numero):
        (String, String, String, f64, Option<String>, String) =
        conn.query_row(
            "SELECT tiers_id, type_piece, statut, remise_globale, depot_id, numero
             FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![piece_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        ).map_err(|_| "Pièce introuvable".to_string())?;

    if type_p != "facture" {
        return Err("Seules les factures peuvent être validées".to_string());
    }
    if statut != "brouillon" {
        return Err(format!("Facture déjà en statut '{}'", statut));
    }

    // Lire les lignes
    let lignes_raw = lire_lignes_raw(&conn, &piece_id)?;
    if lignes_raw.is_empty() {
        return Err("La facture ne contient aucune ligne".to_string());
    }

    // Dépôt par défaut si non spécifié
    let depot_id = match depot_id_opt {
        Some(d) if !d.is_empty() => d,
        _ => conn.query_row(
            "SELECT id FROM depot WHERE est_defaut = 1 LIMIT 1",
            [], |r| r.get(0)
        ).map_err(|_| "Aucun magasin par défaut".to_string())?,
    };

    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur_id = id_utilisateur_par_role(&conn, role);
    let now = maintenant_iso();

    // Le stock bouge une fois, au premier document qui constate le
    // mouvement reel. Si cette facture descend d'un bon de livraison,
    // c'est le bon qui sort la marchandise, au fur et a mesure des
    // livraisons : la facture ne fait plus que l'argent.
    //
    // Sans bon en amont — le cas de toutes les pieces deja en base, et
    // du commercant qui remet la marchandise au comptoir — elle sort le
    // stock elle-meme, exactement comme avant.
    let stock_ailleurs = crate::pieces::stock_confie_a_un_bon(&conn, &piece_id);

    // Ce que le papier affiche, ligne par ligne — voir
    // `parts_de_la_facture`.
    let (parts, total_net) = parts_de_la_facture(&lignes_raw, remise_g);

    // D35 — voir valider_facture_sur_base.
    let client_generique = crate::utils::est_client_generique(conn, &client_id);
    if client_generique {
        let encaisse = if mode_reglement == "comptant" { total_net } else { acompte.unwrap_or(0) };
        crate::coeur::saisie::verifier_vente_passage(&mode_reglement, total_net, encaisse)?;
    }
    juger_validation(&mode_reglement, mode_paiement.as_deref(), acompte, total_net)?;
    if mode_reglement == "credit" {
        crate::plafonds::exiger_credit(conn, crate::coeur::calcul::reste_exigible(total_net, acompte.unwrap_or(0)))?;
    }
    let le_comptant = client_generique && crate::passage::est_le_comptant(conn, &client_id);

    let tx = conn.transaction().map_err(|e| e.to_string())?;

    let client_id = if le_comptant {
        let (id, _code) = crate::passage::creer_fiche(&tx, &now, &auteur_id)?;
        tx.execute(
            "UPDATE piece_commerciale SET tiers_id = ?1 WHERE id = ?2",
            rusqlite::params![id, piece_id],
        )
        .map_err(|e| e.to_string())?;
        id
    } else {
        client_id
    };

    // 1. Créer la vente
    let vente_id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        // piece_id : SANS ce lien, regler_creance ne retrouve pas la
        // piece a passer en 'paye'. Une facture soldee restait 'emis',
        // donc encore modifiable — c'etait le trou signale.
        "INSERT INTO vente
         (id, client_id, depot_id, mode_reglement, auteur_id, statut,
          date_vente, cree_le, modifie_le, cree_par, modifie_par, origine,
          piece_id)
         VALUES (?1,?2,?3,?4,?5,'creance_ouverte',?6,?7,?8,?9,?10,'app',?11)",
        rusqlite::params![
            vente_id, client_id, depot_id, mode_reglement,
            auteur_id, now, now, now, auteur_id, auteur_id, piece_id
        ],
    ).map_err(|e| e.to_string())?;
    // Une facture validee est une vente comme une autre : le prospect
    // devient client ici aussi (D34), pas seulement au comptoir.
    prospect_devient_client(&tx, &client_id, &now)?;

    // 2. Insérer les lignes de vente + décrémenter le stock
    for (i, (art_id, uv_id, qte, prix_u, _remise_pct, taux_tva))
        in lignes_raw.iter().enumerate()
    {
        // Facteur de l'unité de vente
        let facteur: f64 = tx.query_row(
            "SELECT facteur FROM unite_vente WHERE id = ?1",
            rusqlite::params![uv_id], |r| r.get(0),
        ).unwrap_or(1.0);

        // Découvert : marchandise sortie au-dela du stock connu. La
        // colonne n'etait jamais renseignee par cette voie — une
        // facture validee depuis l'ecran Pieces pouvait mettre un stock
        // a -12 sans apparaitre dans « ventes a decouvert », donc sans
        // jamais etre regularisee.
        let qte_base = qte * facteur;
        let dispo: f64 = tx.query_row(
            "SELECT COALESCE(quantite, 0) FROM stock_depot
             WHERE article_id = ?1 AND depot_id = ?2",
            rusqlite::params![art_id, depot_id], |r| r.get(0),
        ).unwrap_or(0.0);
        // D36 : un article qui ne suit pas son stock n'est jamais a decouvert.
        let a_decouvert = crate::coeur::stock::est_a_decouvert(dispo, qte_base)
            && crate::suivi_stock::est_suivi(&tx, art_id);

        for part in &parts[i] {
            tx.execute(
                "INSERT INTO ligne_vente
                 (id, vente_id, article_id, unite_vente_id, depot_source_id,
                  source_approvisionnement, quantite, prix_reference,
                  prix_pratique, taux_tva, montant_tva, vente_a_decouvert,
                  cree_le, origine)
                 VALUES (?1,?2,?3,?4,?5,'stock',?6,?7,?8,?9,?10,?12,?11,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    vente_id, art_id, uv_id, depot_id,
                    part.quantite, prix_u, part.prix_pratique,
                    taux_tva, part.montant_tva, now,
                    a_decouvert as i64
                ],
            ).map_err(|e| e.to_string())?;
        }

        // Décrémenter stock
        // Le stock suit desormais son mouvement : le declencheur
        // `stock_suit_les_mouvements` met le compteur a jour dans la meme
        // transaction. L'ecrire ici le compterait deux fois.
        if !stock_ailleurs {
            tx.execute(
                "INSERT INTO mouvement_stock
                 (id, article_id, depot_id, type_mouvement, quantite_delta,
                  operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine)
                 VALUES (?1,?2,?3,'vente',?4,?5,?6,?7,?8,?9,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    art_id, depot_id, -qte_base,
                    vente_id, auteur_id, now, now, auteur_id
                ],
            ).map_err(|e| e.to_string())?;
        }
    }

    // 3. Numéro de facture lié à la vente
    // La table `facture` legacy n'est plus alimentee : piece_commerciale
    // est le referentiel unique. Elle l'etait encore ici, donc chaque
    // facture validee depuis l'ecran Pieces portait DEUX numeros —
    // GESCOM-… et FAC-…. Le client en voyait un, l'ecran l'autre.

    // 4. Paiement si comptant
    if mode_reglement == "comptant" {
        let mode_p = mode_paiement.as_deref().unwrap_or("especes");
        tx.execute(
            "INSERT INTO paiement
             (id, vente_id, montant, mode, date_paiement,
              auteur_id, cree_le, cree_par, origine)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app')",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                vente_id, total_net, mode_p, now,
                auteur_id, now, auteur_id
            ],
        ).map_err(|e| e.to_string())?;

        tx.execute(
            "UPDATE vente SET statut = 'payee', modifie_le = ?1 WHERE id = ?2",
            rusqlite::params![now, vente_id],
        ).map_err(|e| e.to_string())?;

        // Caisse — encaissement reel, session exigee.
        let session_id = crate::utils::exiger_session_caisse(&tx)?;
        {
            tx.execute(
                "INSERT INTO mouvement_caisse
                 (id, session_id, sens, moyen, montant, motif,
                  operation_id, date_mouvement, cree_le, cree_par, origine)
                 VALUES (?1,?2,'entree',?3,?4,'vente',?5,?6,?7,?8,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(), session_id,
                    mode_p, total_net, vente_id, now, now, auteur_id
                ],
            ).map_err(|e| e.to_string())?;
        }
    } else if let Some(ac) = acompte {
        if ac > 0 {
            let mode_p = mode_paiement.as_deref().unwrap_or("especes");
            tx.execute(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement,
                  auteur_id, cree_le, cree_par, origine)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app')",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    vente_id, ac, mode_p, now,
                    auteur_id, now, auteur_id
                ],
            ).map_err(|e| e.to_string())?;

            // ENTREE de caisse : l'acompte est de l'argent recu. La
            // branche comptant le faisait, pas celle-ci — l'acompte
            // n'apparaissait donc jamais dans le tiroir et la cloture
            // affichait un manque de ce montant.
            // Acompte reellement encaisse : caisse ouverte exigee.
            let sid = crate::utils::exiger_session_caisse(&tx)?;
            {
                tx.execute(
                    "INSERT INTO mouvement_caisse
                     (id, session_id, sens, moyen, montant, motif,
                      operation_id, date_mouvement, cree_le, cree_par, origine)
                     VALUES (?1,?2,'entree',?3,?4,'vente',?5,?6,?7,?8,'app')",
                    rusqlite::params![
                        uuid::Uuid::new_v4().to_string(),
                        sid, mode_p, ac, vente_id, now, now, auteur_id
                    ],
                ).map_err(|e| e.to_string())?;
            }

            let statut_v = if crate::coeur::calcul::reste_exigible(total_net, ac) == 0
                { "payee" } else { "partiellement_payee" };
            tx.execute(
                "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3",
                rusqlite::params![statut_v, now, vente_id],
            ).map_err(|e| e.to_string())?;
        }
    }

    // 5. Statut de la piece selon ce qui est REELLEMENT encaisse.
    //    Soldee -> "validee" (effets produits et rien du).
    //    Acompte ou credit sec -> "emis", passera a "paye" au solde
    //    de la creance (creances.rs).
    let encaisse: i64 = if mode_reglement == "comptant" {
        total_net
    } else {
        acompte.unwrap_or(0)
    };
    // Statuts factures : 'paye' (soldee) ou 'emis' (reste du).
    // 'validee' voulait dire "effets produits", mais toute facture qui
    // existe a produit ses effets — le mot n'apportait rien et faisait
    // doublon avec 'paye'.
    let statut_piece = if crate::coeur::calcul::reste_exigible(total_net, encaisse) == 0
        { "paye" } else { "emis" };

    tx.execute(
        "UPDATE piece_commerciale
         SET statut = ?1, modifie_le = ?2 WHERE id = ?3",
        rusqlite::params![statut_piece, now, piece_id],
    ).map_err(|e| e.to_string())?;
    // D41 : un acompte a 5 F pres du total solde la facture, avec sa
    // trace au journal — dans cette transaction.
    if encaisse > 0 {
        crate::creances::solder_residu(&tx, &vente_id, &auteur_id, &now)?;
    }

    tx.commit().map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "vente_id":      vente_id,
        // Le numero est celui de la piece elle-meme (FAC-…), plus un
        // GESCOM- distinct comme avant.
        "numero_facture": numero,
        "total_net":     total_net,
        "statut_piece":  statut_piece,
        "statut_vente":  if crate::coeur::calcul::reste_exigible(total_net, encaisse) == 0
                         { "payee" }
                         else if encaisse > 0 { "partiellement_payee" }
                         else { "creance_ouverte" },
    }))
}

/// La facture d'une vente du comptoir — voir la version base : dans une
/// transaction, et une seule par vente.
pub fn creer_facture_depuis_vente_sur(
    conn: &rusqlite::Connection,
    vente_id: String,
    client_id: String,
    mode_reglement: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {

    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur_id = id_utilisateur_par_role(&conn, role);
    let now = maintenant_iso();
    let conn = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let piece_id = uuid::Uuid::new_v4().to_string();
    let prise = conn
        .execute("UPDATE vente SET piece_id = ?1 WHERE id = ?2 AND piece_id IS NULL", rusqlite::params![piece_id, vente_id])
        .map_err(|e| e.to_string())?;
    if prise == 0 {
        if let Some(f) = facture_de_la_vente(&conn, &vente_id)? {
            return Ok(f);
        }
        // Un lien vers une piece qui n'existe plus : il se remplace.
        conn.execute("UPDATE vente SET piece_id = ?1 WHERE id = ?2", rusqlite::params![piece_id, vente_id])
            .map_err(|e| e.to_string())?;
    }
    // D35 : le client de la VENTE fait foi. L'ecran passe le « Comptant » ;
    // la vente, elle, est a la fiche de passage creee pour elle.
    let client_id: String = conn
        .query_row("SELECT client_id FROM vente WHERE id = ?1", rusqlite::params![vente_id], |r| r.get(0))
        .unwrap_or(client_id);

    // Numérotation — meme fonction que les pieces saisies manuellement.
    // Avant : COUNT(*) local, en parallele de prochain_numero. Deux
    // compteurs pour la meme sequence FAC- = collision sur numero UNIQUE
    // des qu'une facture est creee des deux cotes.
    let numero = reserver_numero(&conn, "facture")?;

    // Statut selon ce qui est REELLEMENT encaisse, pas selon le mode
    // annonce. Une vente a credit avec acompte n'est ni "emis" tout
    // court (le client a paye une partie) ni soldee.
    let total_vente: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS INTEGER)
         FROM ligne_vente WHERE vente_id = ?1",
        rusqlite::params![vente_id], |r| r.get(0),
    ).unwrap_or(0);

    let total_paye: i64 = conn.query_row(
        "SELECT CAST(COALESCE(SUM(montant), 0) AS INTEGER)
         FROM paiement WHERE vente_id = ?1",
        rusqlite::params![vente_id], |r| r.get(0),
    ).unwrap_or(0);

    let statut = if total_vente > 0
        && crate::coeur::calcul::reste_exigible(total_vente, total_paye) == 0 {
        // Soldee des l'emission — comptant, ou credit paye d'avance.
        // 'paye' et non 'validee' : toute facture existante a produit
        // ses effets, seul le reglement distingue les etats.
        "paye"
    } else {
        // Emise, avec ou sans acompte. Passera a "paye" au solde de la
        // creance (voir creances.rs).
        "emis"
    };
    let _ = &mode_reglement;

    // Créer la pièce
    conn.execute(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          auteur_id, date_piece, remise_globale, note, cree_le, modifie_le, origine)
         VALUES (?1,'facture',?2,?3,'client',?4,?5,?6,0.0,?7,?8,?9,'pos')",
        rusqlite::params![
            piece_id, numero, statut,
            client_id, auteur_id, now,
            if total_paye > 0 && total_paye < total_vente {
                format!("Vente POS — acompte reçu {} F", total_paye)
            } else {
                "Vente POS".to_string()
            },
            now, now
        ],
    ).map_err(|e| e.to_string())?;

    // Copier les lignes de vente → lignes de pièce
    let mut stmt = conn.prepare(
        "SELECT lv.article_id, lv.unite_vente_id, lv.quantite,
                lv.prix_pratique,
                CAST(COALESCE(lv.montant_tva, 0) AS INTEGER),
                CAST(COALESCE(lv.taux_tva, 0.0) AS REAL)
         FROM ligne_vente lv
         WHERE lv.vente_id = ?1"
    ).map_err(|e| e.to_string())?;

    let lignes: Vec<(String, String, f64, i64, i64, f64)> = stmt
        .query_map(rusqlite::params![vente_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?,
                r.get(3)?, r.get(4)?, r.get(5)?))
        }).map_err(|e| e.to_string())?
        .filter_map(|r| r.ok()).collect();

    for (art_id, uv_id, qte, prix, tva, taux_tva) in &lignes {
        // prix_pratique est du TTC (D8). Une ligne_piece stocke du HT,
        // comme les pieces saisies manuellement -> on convertit.
        let montant_ttc = (*prix as f64 * qte).round() as i64;
        let montant_ht  = montant_ttc - *tva;
        let prix_ht = if *qte > 0.0 {
            (montant_ht as f64 / qte).round() as i64
        } else {
            *prix
        };
        conn.execute(
            "INSERT INTO ligne_piece
             (id, piece_id, article_id, unite_vente_id, quantite,
              prix_unitaire, remise_pct, remise_montant,
              taux_tva, montant_tva, montant_ht, cree_le)
             VALUES (?1,?2,?3,?4,?5,?6,0.0,0,?7,?8,?9,?10)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                piece_id, art_id, uv_id, qte,
                prix_ht, taux_tva, tva, montant_ht, now
            ],
        ).map_err(|e| e.to_string())?;
    }

    drop(stmt);
    conn.commit().map_err(|e| e.to_string())?;

    Ok(serde_json::json!({
        "piece_id": piece_id,
        "numero":   numero,
        "statut":   statut,
    }))
}

/// La facture deja liee a cette vente.
fn facture_de_la_vente(conn: &rusqlite::Connection, vente_id: &str) -> Result<Option<serde_json::Value>, String> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT pc.id, pc.numero, pc.statut FROM vente v JOIN piece_commerciale pc ON pc.id = v.piece_id WHERE v.id = ?1",
        rusqlite::params![vente_id],
        |r| {
            Ok(serde_json::json!({
                "piece_id": r.get::<_, String>(0)?,
                "numero":   r.get::<_, String>(1)?,
                "statut":   r.get::<_, String>(2)?,
            }))
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Ancienne porte d'encaissement, gardee pour ses appelants (D27).
///
/// Elle acceptait tout : montant negatif (une « entree » de caisse
/// negative), aucun plafond au reste du, le mode « avoir » sans avoir
/// consomme, et elle reglait une creance irrecouvrable en douce. Elle
/// passe desormais par `regler_creance_datee`, qui porte ces gardes.
pub fn enregistrer_paiement(
    conn: &rusqlite::Connection,
    vente_id: String,
    montant: i64,
    mode: String,
    utilisateur_role: Option<String>,
) -> Result<(), String> {
    crate::creances::regler_creance_datee(conn, vente_id, montant, mode, utilisateur_role, None)
        .map(|_| ())
}

pub fn regler_dette_fournisseur(
    conn: &rusqlite::Connection,
    fournisseur_id: String,
    montant: i64,
    mode: String,
    note: Option<String>,
    // Facture imputee. NULL = reglement global, reparti de la plus
    // ancienne a la plus recente (voir imputer_paiements_fournisseur).
    piece_id: Option<String>,
) -> Result<serde_json::Value, String> {
    regler_dette_fournisseur_datee(conn, fournisseur_id, montant, mode, note, piece_id, None)
}

/// Meme reglement, avec la date de l'affaire — voir la version `Base`.
pub fn regler_dette_fournisseur_datee(
    conn: &rusqlite::Connection,
    fournisseur_id: String,
    montant: i64,
    mode: String,
    note: Option<String>,
    piece_id: Option<String>,
    date_paiement: Option<String>,
) -> Result<serde_json::Value, String> {
    // D27 : un montant negatif serait une sortie de caisse negative —
    // de l'argent qui apparait dans le tiroir.
    crate::coeur::saisie::verifier_montant(montant)?;
    crate::coeur::saisie::verifier_mode_encaissement(&mode)?;
    if let Some(p) = &piece_id {
        use rusqlite::OptionalExtension;
        let trouvee = conn.query_row(
            "SELECT type_piece, statut, tiers_id FROM piece_commerciale WHERE id = ?1",
            rusqlite::params![p], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional().map_err(|e| e.to_string())?;
        juger_piece_reglee(trouvee, &fournisseur_id)?;
    }
    // Le « Fournisseur divers » n'a pas de dette : un reglement sur lui
    // sortirait de l'argent du tiroir vers personne.
    crate::coeur::tiers::refuser_si_fournisseur_divers(
        crate::achats::est_fournisseur_divers(conn, &fournisseur_id),
        "un règlement de dette",
    )?;
    let auteur = id_utilisateur_courant_pub(&conn);
    let now = maintenant_iso();
    let (date_affaire, libelle_caisse) = date_du_reglement(&now, date_paiement.as_deref())?;

    // AVANT toute ecriture : cette fonction n'ouvre pas de transaction,
    // donc un refus plus bas laisserait un paiement fournisseur
    // enregistre sans mouvement de caisse en face — pire que le mal
    // qu'on corrige.
    let sid = crate::utils::exiger_session_caisse(&conn)?;

    // Repartition ECRITE, pas devinee a la lecture.
    //
    // Un reglement global s'enregistrait avec `piece_id = NULL` et la
    // repartition n'existait qu'en memoire, le temps de poser un statut.
    // Or tous les ecrans lisent le paye d'une facture par
    // `WHERE pf.piece_id = pc.id` : un paiement sans `piece_id`
    // n'appartient a aucune facture. La piece affichait donc « Paye »
    // AVEC un reste du egal au total, pendant que la fiche fournisseur
    // — qui somme tous les paiements du tiers — paraissait juste.
    //
    // On ecrit desormais une ligne de paiement PAR facture couverte.
    let parts: Vec<(Option<String>, i64)> = match piece_id {
        // Imputation explicite depuis l'ecran Pieces : rien a repartir.
        Some(pid) => vec![(Some(pid), montant)],
        None => {
            let mut st = conn.prepare(
                "SELECT pc.id,
                        CAST(COALESCE((SELECT SUM(lp.montant_ht + lp.montant_tva)
                           FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0)
                        - COALESCE((SELECT SUM(pf.montant)
                           FROM paiement_fournisseur pf WHERE pf.piece_id = pc.id), 0)
                        AS INTEGER)
                 FROM piece_commerciale pc
                 WHERE pc.tiers_type = 'fournisseur' AND pc.tiers_id = ?1
                   AND pc.type_piece = 'facture_fournisseur'
                   AND pc.statut NOT IN ('annule', 'brouillon')
                 ORDER BY pc.date_piece ASC"
            ).map_err(|e| e.to_string())?;

            let ouvertes: Vec<(String, i64)> = st.query_map(
                rusqlite::params![fournisseur_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

            crate::coeur::calcul::repartir_reglement(montant, &ouvertes)
        }
    };

    for (pid, part) in &parts {
        conn.execute(
            "INSERT INTO paiement_fournisseur
             (id, fournisseur_id, montant, mode, note, auteur_id,
              date_paiement, cree_le, origine, piece_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app',?9)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                fournisseur_id, part, mode, note, auteur, date_affaire, now, pid
            ],
        ).map_err(|e| e.to_string())?;
    }

    // Recalculer les statuts des factures de ce fournisseur.
    let soldees = imputer_paiements_fournisseur(&conn, &fournisseur_id, &now)?;

    // SORTIE de caisse : le reglement d'une dette sort de l'argent du
    // tiroir. Sans ce mouvement, la cloture affiche un excedent.
    {
        conn.execute(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif, libelle,
              operation_id, date_mouvement, cree_le, cree_par, origine)
             VALUES (?1,?2,'sortie',?3,?4,'reglement_fournisseur',?9,?5,?6,?7,?8,'app')",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                sid, mode, montant, fournisseur_id, now, now, auteur, libelle_caisse
            ],
        ).ok();
    }

    conn.execute(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement)
         VALUES (?1,'paiement_fournisseur','fournisseur',?2,?3,?4,'app',?5)",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            fournisseur_id, auteur,
            format!(r#"{{"montant":{},"mode":"{}"}}"#, montant, mode),
            now
        ],
    ).ok();

    Ok(serde_json::json!({
        "montant":  montant,
        // Numeros des factures passees a "paye" par ce reglement.
        "soldees":  soldees,
    }))
}

pub fn imputer_paiements_fournisseur(
    conn: &rusqlite::Connection,
    fournisseur_id: &str,
    now: &str,
) -> Result<Vec<String>, String> {
    // L'affectation est ECRITE d'abord, puis les statuts se deduisent
    // des seuls paiements imputes.
    //
    // Il y avait ici une « enveloppe » : la somme des paiements non
    // imputes, repartie EN MEMOIRE sur les factures pour poser un
    // statut. C'est exactement ce qui faisait diverger l'ecran Pieces
    // (qui lit `WHERE pf.piece_id = pc.id`) de la fiche fournisseur.
    // Corrige a l'ecriture des reglements, le trou subsistait pour les
    // avances : un sur-paiement restait NULL et se retrouvait reparti
    // en memoire des qu'une facture arrivait — meme bug, plus discret.
    //
    // Sans enveloppe, les deux vues lisent la meme chose par
    // construction : il n'y a plus qu'une source.
    reallouer_globaux(conn, fournisseur_id, now)?;

    let mut stmt = conn.prepare(
        "SELECT pc.id, pc.numero, pc.statut,
                CAST(COALESCE((SELECT SUM(lp.montant_ht + lp.montant_tva)
                   FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0) AS INTEGER),
                CAST(COALESCE((SELECT SUM(pf.montant)
                   FROM paiement_fournisseur pf WHERE pf.piece_id = pc.id), 0) AS INTEGER)
         FROM piece_commerciale pc
         WHERE pc.tiers_type = 'fournisseur' AND pc.tiers_id = ?1
           AND pc.type_piece = 'facture_fournisseur'
           AND pc.statut NOT IN ('annule', 'brouillon')
         ORDER BY pc.date_piece ASC"
    ).map_err(|e| e.to_string())?;

    let factures: Vec<(String, String, String, i64, i64)> = stmt.query_map(
        rusqlite::params![fournisseur_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        }
    ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();

    let mut soldees = Vec::new();

    for (piece_id, numero, statut_actuel, total, impute) in factures {
        let couvert = impute;

        // Meme seuil que le cote client : un residu d'arrondi ne doit
        // pas laisser une FAF eternellement "emis" (D41).
        let nouveau = if total > 0
            && crate::coeur::calcul::reste_exigible(total, couvert) == 0
            { "paye" } else { "emis" };
        if nouveau != statut_actuel {
            conn.execute(
                "UPDATE piece_commerciale SET statut = ?1, modifie_le = ?2
                 WHERE id = ?3",
                rusqlite::params![nouveau, now, piece_id],
            ).map_err(|e| e.to_string())?;
        }
        if nouveau == "paye" {
            soldees.push(numero);
        }
    }

    Ok(soldees)
}

pub fn reallouer_globaux(
    conn: &rusqlite::Connection,
    fournisseur_id: &str,
    _now: &str,
) -> Result<i64, String> {
    let mut st = conn.prepare(
        "SELECT id, montant, mode, note, auteur_id, date_paiement, cree_le
         FROM paiement_fournisseur
         WHERE fournisseur_id = ?1 AND piece_id IS NULL
         ORDER BY date_paiement ASC"
    ).map_err(|e| e.to_string())?;
    let globales: Vec<(String, i64, String, Option<String>, Option<String>, String, String)> =
        st.query_map(rusqlite::params![fournisseur_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
        }).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
    drop(st);

    let mut reparties = 0_i64;

    // `cree_le` reste celui de la saisie : c'est lui qui dit dans quelle
    // session l'argent est sorti (A6).
    for (id, montant, mode, note, auteur, date_p, saisi_le) in globales {
        // Restes relus A CHAQUE ligne : la precedente vient de les
        // reduire.
        let mut st = conn.prepare(
            "SELECT pc.id,
                    CAST(COALESCE((SELECT SUM(lp.montant_ht + lp.montant_tva)
                       FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0)
                    - COALESCE((SELECT SUM(pf.montant)
                       FROM paiement_fournisseur pf WHERE pf.piece_id = pc.id), 0)
                    AS INTEGER)
             FROM piece_commerciale pc
             WHERE pc.tiers_type = 'fournisseur' AND pc.tiers_id = ?1
               AND pc.type_piece = 'facture_fournisseur'
               AND pc.statut NOT IN ('annule', 'brouillon')
             ORDER BY pc.date_piece ASC"
        ).map_err(|e| e.to_string())?;
        let ouvertes: Vec<(String, i64)> = st.query_map(
            rusqlite::params![fournisseur_id], |r| Ok((r.get(0)?, r.get(1)?)),
        ).map_err(|e| e.to_string())?.filter_map(|r| r.ok()).collect();
        drop(st);

        let parts = crate::coeur::calcul::repartir_reglement(montant, &ouvertes);

        // Rien d'imputable : avance legitime, on la laisse telle quelle.
        if parts.iter().all(|(p, _)| p.is_none()) {
            continue;
        }

        conn.execute(
            "DELETE FROM paiement_fournisseur WHERE id = ?1",
            rusqlite::params![id],
        ).map_err(|e| e.to_string())?;

        for (pid, part) in &parts {
            conn.execute(
                "INSERT INTO paiement_fournisseur
                 (id, fournisseur_id, montant, mode, note, auteur_id,
                  date_paiement, cree_le, origine, piece_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'reimputation',?9)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    fournisseur_id, part, mode, note, auteur, date_p, saisi_le, pid
                ],
            ).map_err(|e| e.to_string())?;
        }
        reparties += 1;
    }

    Ok(reparties)
}

// =====================================================================
//  LA FONDATION, SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================
//
// Quatrieme lot du portage. PAS encore `creer_vente` ni
// `valider_facture` : 280 et 290 lignes de logique d'argent, ou une
// erreur ne se corrige pas par un clic. Elles viennent ensuite, seules,
// avec leurs propres scenarios.
//
// Ce qui est porte ici est ce dont TOUT le reste depend :
//
// - `suivant` — le compteur de numerotation. C'est la piece la plus
//   sensible a la concurrence de tout le noyau : l'ancienne lecture par
//   MAX() produisait 5 doublons sur 100 sous quatre connexions. Un seul
//   ordre SQL, `ON CONFLICT ... RETURNING`, que les deux moteurs
//   acceptent ;
// - de quoi savoir QUI ecrit, et lire les lignes d'une piece.

use crate::base::{Acces, Base};
use crate::parametres;

pub fn id_utilisateur_courant_sur(base: &mut impl Acces) -> String {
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

/// L'auteur a inscrire, d'apres son role.
///
/// Le repli sur l'utilisateur courant est delibere : une ecriture
/// d'argent ne doit jamais echouer parce qu'on ne sait pas exactement
/// qui la fait. Elle s'ecrit, et le journal dit ce qu'on savait.
pub fn id_utilisateur_par_role_sur(base: &mut impl Acces, role: &str) -> String {
    if let Some(id) = crate::auteur::courant() {
        return id;
    }
    base.lire_une(
        "SELECT u.id FROM utilisateur u
         JOIN role r ON r.id = u.role_id
         WHERE r.nom = ?1 AND u.actif = 1 LIMIT 1",
        &parametres![role],
        |r| r.get::<String>(0),
    )
    .ok()
    .flatten()
    .unwrap_or_else(|| id_utilisateur_courant_sur(base))
}

/// Le prochain rang d'un compteur, reserve pour l'appelant.
///
/// Un seul ordre SQL : l'increment et sa lecture ne peuvent pas etre
/// separes par une autre connexion. Les faire en deux temps rouvrirait
/// exactement la fenetre qu'on a fermee — et cette fenetre valait
/// 5 doublons sur 100 numeros, mesures.
/// Version serveur de `prospect_devient_client` : dans la transaction
/// de la vente (`&mut impl Acces`), erreur propagee.
pub fn prospect_devient_client_sur(
    acces: &mut impl Acces,
    client_id: &str,
    dossier: &str,
    now: &str,
) -> Result<(), String> {
    acces
        .executer(
            "UPDATE client SET statut = 'client', devenu_client_le = ?1, raison_sortie = NULL, modifie_le = ?1
             WHERE id = ?2 AND dossier_id = ?3 AND statut = 'prospect'",
            &parametres![now, client_id, dossier],
        )
        .map_err(|e| e.0)?;
    acces
        .executer(
            "UPDATE client SET parti_le = NULL, raison_sortie = NULL, revenu_le = ?1, modifie_le = ?1
             WHERE id = ?2 AND dossier_id = ?3 AND parti_le IS NOT NULL",
            &parametres![now, client_id, dossier],
        )
        .map(|_| ())
        .map_err(|e| e.0)
}

pub fn suivant_sur(base: &mut impl Acces, cle: &str) -> Result<i64, String> {
    let cle = crate::dossiers::cle_compteur(base.dossier(), cle);
    let cle = cle.as_str();
    base.lire_une(
        "INSERT INTO compteur_piece (cle, dernier) VALUES (?1, 1)
         ON CONFLICT (cle) DO UPDATE SET dernier = compteur_piece.dernier + 1
         RETURNING dernier",
        &parametres![cle],
        |r| r.get::<i64>(0),
    )
    .map_err(|e| format!("Numérotation impossible ({cle}) : {}", e.0))?
    .ok_or_else(|| format!("Numérotation impossible ({cle}) : aucun rang rendu"))
}

/// Reserve le prochain numero d'une serie, et le rend.
///
/// **Ceci ecrit en base** : chaque appel consomme un numero, ce n'est
/// pas un apercu.
pub fn reserver_numero_sur(base: &mut impl Acces, type_piece: &str) -> Result<String, String> {
    let annee = chrono::Local::now().format("%Y").to_string();
    let prefix = prefixe_de(type_piece);
    let cle = format!("{prefix}-{annee}");
    let rang = suivant_sur(base, &cle)?;
    // Le compteur est par dossier mais `piece_commerciale.numero` est
    // unique sur TOUTE la base : un second dossier prefixe ses numeros
    // de son code (« QUINC-FAF-2026-00001 »), comme ses codes clients
    // (`dossiers::prefixe_de_code_sur`). Sans cela, sa premiere piece
    // de chaque type heurtait celle du dossier d'origine (ETAPES 25/09).
    let prefixe_dossier = crate::dossiers::prefixe_de_code_sur(base)?;
    Ok(format!("{prefixe_dossier}{prefix}-{annee}-{rang:05}"))
}

/// Le prefixe d'une serie.
///
/// Extrait pour que les deux versions — SQLite et Base — ne puissent
/// pas diverger : un prefixe qui change d'un cote donnerait deux series
/// pour le meme type de piece, et la contrainte UNIQUE finirait par
/// bloquer une vente au comptoir.
pub fn prefixe_de(type_piece: &str) -> &'static str {
    match type_piece {
        "devis" => "DEV",
        "proforma" => "PRO",
        "commande_client" => "CMD",
        "bon_livraison" => "BL",
        "facture" => "FAC",
        "facture_acompte" => "ACP",
        "avoir_client" => "AVC",
        "bon_commande_fournisseur" => "BCF",
        "bon_reception" => "BRF",
        "facture_fournisseur" => "FAF",
        "avoir_fournisseur" => "AVF",
        "fiche_paie" => "PAIE",
        _ => "PIE",
    }
}

/// Les lignes d'une piece : article, unite, quantite, prix, remise, TVA.
pub fn lire_lignes_raw_sur(
    base: &mut impl Acces,
    piece_id: &str,
) -> Result<Vec<(String, String, f64, i64, f64, f64)>, String> {
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        "SELECT article_id, unite_vente_id, quantite, prix_unitaire,
                remise_pct, taux_tva
         FROM ligne_piece WHERE piece_id = ?1 AND dossier_id = ?2",
        &parametres![piece_id, dossier],
        |r| {
            Ok((
                r.get::<String>(0)?,
                r.get::<String>(1)?,
                r.get::<f64>(2)?,
                r.get::<i64>(3)?,
                r.get::<f64>(4)?,
                r.get::<f64>(5)?,
            ))
        },
    )
    .map_err(|e| e.0)
}

/// Un client est-il le client de passage ? `client` est cloisonnee.
fn est_client_generique_sur(base: &mut Base, dossier: &str, client_id: &str) -> bool {
    base.lire_une(
        "SELECT est_generique FROM client WHERE id = ?1 AND dossier_id = ?2",
        &parametres![client_id, dossier],
        |r| r.get::<i64>(0),
    )
    .ok()
    .flatten()
    .map(|v| v != 0)
    .unwrap_or(false)
}

// =====================================================================
//  LA VENTE ET LA FACTURE, SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================
//
// Le morceau annonce a part dans ETAPES.md : « 280 et 290 lignes de
// logique d'argent, ou une erreur ne se corrige pas par un clic ».
// Le texte suit `creer_vente_sur` / `valider_facture_sur`
// (rusqlite) pas a pas — meme ordre d'ecriture, memes refus, memes
// messages — avec deux differences systematiques :
//
// 1. Chaque table de TABLES_CLOISONNEES touchee porte son
//    `dossier_id`, lu UNE FOIS dans `dossier` avant la transaction et
//    clone a chaque parametre : la connexion peut changer de dossier
//    entre deux appels, pas au milieu d'une vente.
// 2. `article` et `unite_vente` n'en portent pas (D3) : aucun filtre
//    sur elles, comme partout ailleurs dans le portage.
//
// Le filet est le meme esprit que `tests_multi_depot` cote SQLite :
// des scenarios qui verifient ce que le SQL fait REELLEMENT a la base,
// pas seulement que la fonction rend `Ok`.

pub fn creer_vente_sur_base(
    base: &mut Base,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
) -> Result<serde_json::Value, String> {
    creer_vente_datee_sur_base(
        base, client_id, depot_id, mode_reglement, lignes, utilisateur_role,
        montant_paye, mode_paiement, avoir_montant, None,
    )
}

/// La vente, avec la date de l'AFFAIRE.
///
/// `date_vente` : le jour ou la vente a eu lieu, quand ce n'est pas
/// aujourd'hui — on note sur papier et on saisit le soir. Passe par la
/// regle pure de `coeur::dates` (pas de futur, pas de recul au-dela de
/// la fenetre). QUI a le droit d'antidater est une permission, verifiee
/// par le serveur.
///
/// Deux dates, deux faits : la vente et son paiement portent la date de
/// l'affaire ; le MOUVEMENT DE CAISSE garde l'instant present, parce
/// que l'argent entre dans le tiroir maintenant, et la caisse se lit par
/// session, jamais par date. Son libelle dit d'ou il vient.
#[allow(clippy::too_many_arguments)]
pub fn creer_vente_datee_sur_base(
    base: &mut Base,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
    date_vente: Option<String>,
) -> Result<serde_json::Value, String> {
    creer_vente_avec_cle_sur_base(
        base, None, client_id, depot_id, mode_reglement, lignes, utilisateur_role,
        montant_paye, mode_paiement, avoir_montant, date_vente,
    )
}

/// Une cle que porte deja la vente d'un autre dossier.
const CLE_PRISE: &str = "Cette vente n'a pas pu s'enregistrer sous sa clé. Valider de nouveau.";

/// La cle d'une vente : un uuid, ou rien. Mise en forme : la meme cle
/// ecrite en majuscules est la meme vente.
fn lire_cle(cle: Option<String>) -> Result<Option<String>, String> {
    match cle.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => Ok(None),
        Some(c) => uuid::Uuid::parse_str(c)
            .map(|u| Some(u.to_string()))
            .map_err(|_| "Clé de vente illisible : un uuid est attendu.".to_string()),
    }
}

/// La reponse de `creer_vente` relue d'une vente deja ecrite : celle du
/// premier appel, avec `deja_enregistree`. `regle` ne compte que ce qui
/// s'est ecrit AVEC la vente — un reglement venu depuis n'y change rien.
/// Le code n'est dit que pour une fiche de passage, donc quand la vente
/// n'est pas au client demande (D35).
fn reponse_du_rejeu(
    vente_id: &str,
    client_demande: &str,
    client_id: String,
    code: String,
    lignes: &[(i64, f64)],
    regle: i64,
) -> serde_json::Value {
    use crate::coeur::calcul::{libelle_statut_vente, montant_ligne, statut_vente};
    let total: i64 = lignes.iter().map(|(prix, q)| montant_ligne(*prix, *q)).sum();
    let code = (client_id != client_demande).then_some(code);
    serde_json::json!({
        "vente_id":         vente_id,
        "total":            total,
        "total_regle":      regle,
        "reste":            total - regle,
        "statut":           libelle_statut_vente(&statut_vente(total, regle)),
        "client_id":        client_id,
        "client_code":      code,
        "deja_enregistree": true,
    })
}

/// La vente, avec la cle tiree par l'ecran (E1).
///
/// Le reseau tombe apres la reponse : le caissier voit « Erreur », garde
/// son panier et revalide. La cle — un uuid tire une fois par panier —
/// devient l'identifiant de la vente : un second appel la retrouve et rend
/// la meme reponse, sans rien ecrire. Cherchee AVANT tous les refus : la
/// caisse fermee entre-temps ne fait pas d'une vente ecrite une erreur.
#[allow(clippy::too_many_arguments)]
pub fn creer_vente_avec_cle_sur_base(
    base: &mut Base,
    cle: Option<String>,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
    date_vente: Option<String>,
) -> Result<serde_json::Value, String> {
    let cle = lire_cle(cle)?;
    if let Some(c) = &cle {
        if let Some(deja) = vente_deja_enregistree_sur(base, c, &client_id)? {
            return Ok(deja);
        }
    }
    let vente_id = cle.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    match ecrire_vente_sur_base(
        base, vente_id.clone(), client_id.clone(), depot_id, mode_reglement, lignes, utilisateur_role,
        montant_paye, mode_paiement, avoir_montant, date_vente,
    )? {
        Some(r) => Ok(r),
        // Deux envois en meme temps : l'autre a ecrit le premier.
        None => vente_deja_enregistree_sur(base, &vente_id, &client_id)?.ok_or_else(|| CLE_PRISE.to_string()),
    }
}

/// Une vente du dossier deja ecrite sous cette cle.
fn vente_deja_enregistree_sur(
    base: &mut Base,
    vente_id: &str,
    client_demande: &str,
) -> Result<Option<serde_json::Value>, String> {
    let dossier = base.dossier().to_string();
    let vente = base
        .lire_une(
            "SELECT v.client_id, COALESCE(v.client_code, c.code)
             FROM vente v JOIN client c ON c.id = v.client_id WHERE v.id = ?1 AND v.dossier_id = ?2",
            &parametres![vente_id, dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?)),
        )
        .map_err(|e| e.0)?;
    let Some((client_id, code)) = vente else { return Ok(None) };
    let lignes: Vec<(i64, f64)> = base
        .lire_plusieurs(
            "SELECT prix_pratique, quantite FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
            &parametres![vente_id, dossier.clone()],
            |r| Ok((r.get::<i64>(0)?, r.get::<f64>(1)?)),
        )
        .map_err(|e| e.0)?;
    let regle = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(p.montant), 0) AS BIGINT) FROM paiement p JOIN vente v ON v.id = p.vente_id
             WHERE v.id = ?1 AND p.cree_le = v.cree_le AND v.dossier_id = ?2",
            &parametres![vente_id, dossier],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);
    Ok(Some(reponse_du_rejeu(vente_id, client_demande, client_id, code, &lignes, regle)))
}

/// L'ecriture de la vente. `None` : cette cle porte deja une vente, rien
/// ne s'est ecrit.
#[allow(clippy::too_many_arguments)]
fn ecrire_vente_sur_base(
    base: &mut Base,
    vente_id: String,
    client_id: String,
    depot_id: String,
    mode_reglement: String,
    lignes: Vec<ParamsLigneInput>,
    utilisateur_role: Option<String>,
    montant_paye: Option<i64>,
    mode_paiement: Option<String>,
    avoir_montant: Option<i64>,
    date_vente: Option<String>,
) -> Result<Option<serde_json::Value>, String> {
    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let dossier = base.dossier().to_string();
    let auteur_id = id_utilisateur_par_role_sur(base, role);
    let now = maintenant_iso();
    let (date_affaire, libelle_caisse) = date_de_l_affaire(&now, date_vente.as_deref())?;

    let client_generique = est_client_generique_sur(base, &dossier, &client_id);

    // D27 — la saisie se juge ici, pas a l'ecran : la commande
    // s'appelle aussi sans lui.
    crate::coeur::saisie::verifier_mode_reglement(&mode_reglement)?;
    verifier_lignes_de_vente(&lignes)?;
    // Facteur et prix de reference RELUS en base : ceux du poste ne se
    // croient pas. La remise se juge sur eux.
    let mut lignes = lignes;
    crate::unites::relire_vente_sur(base, &mut lignes)?;
    crate::plafonds::exiger_remises_sur(base, &lignes.iter().map(|l| (l.prix_reference, l.prix_pratique)).collect::<Vec<_>>())?;
    if montant_paye.unwrap_or(0) > 0 {
        crate::coeur::saisie::verifier_mode_encaissement(mode_paiement.as_deref().unwrap_or("especes"))?;
    }

    // Un encaissement reel exige une caisse ouverte : sans session,
    // l'argent entre dans le tiroir sans `mouvement_caisse`, et la
    // cloture du soir affiche un excedent inexplicable. Verifie AVANT
    // la transaction, comme les autres refus — rien a defaire.
    if montant_paye.unwrap_or(0) > 0 {
        crate::caisses::exiger_sur(base, None)?;
    }

    // D40 — refus AVANT d'ouvrir la transaction.
    if mode_reglement == "credit" && client_generique {
        return Err(
            "Pas de crédit pour un client comptant. \
             Créer ou sélectionner le client d'abord."
                .to_string(),
        );
    }
    // D35 — un client de passage paie en entier, a la vente.
    if client_generique {
        crate::coeur::saisie::verifier_vente_passage(
            &mode_reglement, total_des_lignes(&lignes), montant_paye.unwrap_or(0))?;
    }
    let le_comptant = client_generique && crate::passage::est_le_comptant_sur(base, &client_id);

    let mut tx = base.transaction().map_err(|e| e.0)?;

    // D35 — une vente au « Comptant » a sa fiche de passage, creee ici,
    // dans la transaction : le numero PAS- se rend si la vente echoue.
    let (client_id, code_client) = if le_comptant {
        let (id, code) = crate::passage::creer_fiche_sur(&mut tx, &now, &auteur_id)?;
        (id, Some(code))
    } else {
        (client_id, None)
    };

    let ecrites = tx.executer(
        "INSERT INTO vente
         (id, client_id, depot_id, mode_reglement, auteur_id, statut,
          date_vente, cree_le, modifie_le, cree_par, modifie_par, origine, dossier_id)
         VALUES (?1,?2,?3,?4,?5,'creance_ouverte',?6,?7,?8,?9,?10,'app',?11)
         ON CONFLICT (id) DO NOTHING",
        &parametres![
            vente_id.clone(),
            client_id.clone(),
            depot_id.clone(),
            mode_reglement.clone(),
            auteur_id.clone(),
            date_affaire.clone(),
            now.clone(),
            now.clone(),
            auteur_id.clone(),
            auteur_id.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    if ecrites == 0 {
        return Ok(None); // la transaction se defait, fiche de passage comprise
    }

    let mut total: i64 = 0;

    for ligne in &lignes {
        let ligne_id = uuid::Uuid::new_v4().to_string();
        let montant = (ligne.prix_pratique as f64 * ligne.quantite).round() as i64;
        let taux_tva = ligne.taux_tva.unwrap_or(0.0);
        // TVA incluse dans le prix TTC — extraction : montant × taux / (1 + taux)
        let montant_tva = if taux_tva > 0.0 {
            (montant as f64 * taux_tva / (1.0 + taux_tva)).round() as i64
        } else {
            0
        };
        total += montant;

        // Decouvert : recalcule ICI, dans la transaction, jamais pris
        // du POS — meme raisonnement que la version SQLite.
        let qte_base = ligne.quantite * ligne.facteur;
        let dispo: f64 = tx
            .lire_une(
                "SELECT COALESCE(quantite, 0) FROM stock_depot
                 WHERE article_id = ?1 AND depot_id = ?2 AND dossier_id = ?3",
                &parametres![
                    ligne.article_id.clone(),
                    ligne.depot_source_id.clone(),
                    dossier.clone()
                ],
                |r| r.get::<f64>(0),
            )
            .ok()
            .flatten()
            .unwrap_or(0.0);
        // D36 : un article qui ne suit pas son stock n'est jamais a decouvert.
        let a_decouvert = (crate::coeur::stock::est_a_decouvert(dispo, qte_base)
            || ligne.a_decouvert.unwrap_or(false))
            && crate::suivi_stock::est_suivi_sur(&mut tx, &ligne.article_id);

        tx.executer(
            "INSERT INTO ligne_vente
             (id, vente_id, article_id, unite_vente_id, depot_source_id,
              source_approvisionnement, quantite, prix_reference, prix_pratique,
              taux_tva, montant_tva, vente_a_decouvert, cree_le, origine, dossier_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'app',?14)",
            &parametres![
                ligne_id.clone(),
                vente_id.clone(),
                ligne.article_id.clone(),
                ligne.unite_vente_id.clone(),
                ligne.depot_source_id.clone(),
                ligne.source_approvisionnement.clone(),
                ligne.quantite,
                ligne.prix_reference,
                ligne.prix_pratique,
                taux_tva,
                montant_tva,
                a_decouvert as i64,
                now.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;

        // Le stock suit desormais son mouvement : le declencheur cote
        // SQLite (ou l'ecriture directe cote PostgreSQL, voir
        // `donnees_demo`) met le compteur a jour dans la meme
        // transaction. L'ecrire ici le compterait deux fois.
        tx.executer(
            "INSERT INTO mouvement_stock
             (id, article_id, depot_id, type_mouvement, quantite_delta,
              operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1,?2,?3,'vente',?4,?5,?6,?7,?8,?9,'app',?10)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                ligne.article_id.clone(),
                ligne.depot_source_id.clone(),
                -qte_base,
                vente_id.clone(),
                auteur_id.clone(),
                now.clone(),
                now.clone(),
                auteur_id.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;

        // §7 — Tracer la remise. Non bloquant, comme la version SQLite.
        if ligne.prix_pratique < ligne.prix_reference {
            let _ = tx.executer(
                "INSERT INTO journal
                 (id, type_evenement, entite_type, entite_id, auteur_id,
                  ancien_valeur, nouveau_valeur, origine, date_evenement, dossier_id)
                 VALUES (?1,'remise_accordee','ligne_vente',?2,?3,?4,?5,'app',?6,?7)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    ligne_id,
                    auteur_id.clone(),
                    ligne.prix_reference.to_string(),
                    ligne.prix_pratique.to_string(),
                    now.clone(),
                    dossier.clone()
                ],
            );
        }
    }

    // =================================================================
    //  Reglement — DANS la transaction. Une coupure au milieu
    //  laisserait le stock sorti et la vente en creance ouverte alors
    //  que le client a paye.
    // =================================================================
    let mut total_regle: i64 = 0;

    // ---- Avoirs (du plus ancien au plus recent) ----
    let avoir_demande = if client_generique {
        0
    } else {
        avoir_montant.unwrap_or(0).min(total)
    };
    if avoir_demande > 0 {
        let avoirs: Vec<(String, i64, Option<String>)> = tx
            .lire_plusieurs(
                "SELECT id, montant, piece_id FROM avoir
                 WHERE client_id = ?1 AND statut = 'ouvert' AND dossier_id = ?2
                 ORDER BY cree_le ASC",
                &parametres![client_id.clone(), dossier.clone()],
                |r| {
                    Ok((
                        r.get::<String>(0)?,
                        r.get::<i64>(1)?,
                        r.get::<Option<String>>(2)?,
                    ))
                },
            )
            .map_err(|e| e.0)?;

        let mut reste = avoir_demande;
        for (avoir_id, montant_avoir, piece_avoir) in avoirs {
            if reste <= 0 {
                break;
            }
            tx.executer(
                "UPDATE avoir SET statut = 'consomme', vente_utilisation_id = ?1
                 WHERE id = ?2 AND dossier_id = ?3",
                &parametres![vente_id.clone(), avoir_id, dossier.clone()],
            )
            .map_err(|e| e.0)?;

            if montant_avoir > reste {
                // Solde non consomme : nouvel avoir ouvert. `piece_id`
                // herite : l'AVC d'origine continue d'afficher le
                // credit restant.
                tx.executer(
                    "INSERT INTO avoir
                     (id, client_id, piece_id, montant, statut, cree_le, origine, dossier_id)
                     VALUES (?1,?2,?3,?4,'ouvert',?5,'avoir_solde',?6)",
                    &parametres![
                        uuid::Uuid::new_v4().to_string(),
                        client_id.clone(),
                        piece_avoir,
                        montant_avoir - reste,
                        now.clone(),
                        dossier.clone()
                    ],
                )
                .map_err(|e| e.0)?;
                total_regle += reste;
                reste = 0;
            } else {
                total_regle += montant_avoir;
                reste -= montant_avoir;
            }
        }

        if total_regle > 0 {
            tx.executer(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement, auteur_id,
                  cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,?3,'avoir',?4,?5,?6,?7,'app',?8)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    vente_id.clone(),
                    total_regle,
                    now.clone(),
                    auteur_id.clone(),
                    now.clone(),
                    auteur_id.clone(),
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }
    }

    // ---- Encaissement ----
    let mode_p = mode_paiement.as_deref().unwrap_or("especes");
    let a_encaisser = montant_paye.unwrap_or(0).min(total - total_regle).max(0);
    if a_encaisser > 0 {
        tx.executer(
            "INSERT INTO paiement
             (id, vente_id, montant, mode, date_paiement, auteur_id,
              cree_le, cree_par, origine, dossier_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app',?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                vente_id.clone(),
                a_encaisser,
                mode_p,
                date_affaire.clone(),
                auteur_id.clone(),
                now.clone(),
                auteur_id.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
        total_regle += a_encaisser;

        // Caisse — uniquement les reglements reels, jamais les avoirs.
        let session: Option<String> = tx
            .lire_une(
                "SELECT id FROM session_caisse WHERE statut = 'ouverte' AND dossier_id = ?1 LIMIT 1",
                &parametres![dossier.clone()],
                |r| r.get::<String>(0),
            )
            .ok()
            .flatten();
        if let Some(sid) = session {
            // `date_mouvement` = maintenant, JAMAIS la date de la vente :
            // l'argent entre dans le tiroir a cet instant. Le libelle,
            // lui, dit de quel jour vient cette vente.
            let _ = tx.executer(
                "INSERT INTO mouvement_caisse
                 (id, session_id, sens, moyen, montant, motif, libelle,
                  operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,'entree',?3,?4,'vente',CAST(?10 AS TEXT),?5,?6,?7,?8,'app',?9)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    sid,
                    mode_p,
                    a_encaisser,
                    vente_id.clone(),
                    now.clone(),
                    now.clone(),
                    auteur_id.clone(),
                    dossier.clone(),
                    libelle_caisse.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }
    }
    crate::plafonds::exiger_credit_sur(&mut tx, crate::coeur::calcul::reste_exigible(total, total_regle))?;

    // ---- Statut final ----
    let statut = if total_regle >= total {
        "payee"
    } else if total_regle > 0 {
        "partiellement_payee"
    } else {
        "creance_ouverte"
    };
    tx.executer(
        "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
        &parametres![statut, now.clone(), vente_id.clone(), dossier.clone()],
    )
    .map_err(|e| e.0)?;
    // D41 : un encaissement a 5 F pres solde la vente des maintenant,
    // dans cette transaction.
    let statut = if crate::creances::solder_residu_sur(&mut tx, &vente_id, &auteur_id, &now)? > 0 {
        "payee"
    } else {
        statut
    };

    // PLAN-EQUIPE, H-2 (D34) : un prospect devient client tout seul a
    // sa premiere vente — pas de bouton « convertir » a chercher. Sans
    // effet sur un client deja 'client'.
    prospect_devient_client_sur(&mut tx, &client_id, &dossier, &now)?;

    // La table `facture` legacy n'est PLUS alimentee : piece_commerciale
    // est le referentiel unique des documents.

    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'vente_creee','vente',?2,?3,?4,'app',?5,?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(),
            vente_id.clone(),
            auteur_id,
            format!(r#"{{"total":{total},"regle":{total_regle}}}"#),
            now,
            dossier
        ],
    );

    tx.valider().map_err(|e| e.0)?;

    // `reponse_du_rejeu` rend la meme, relue en base : une cle ajoutee ici
    // s'ajoute la-bas.
    Ok(Some(serde_json::json!({
        "vente_id":    vente_id,
        "total":       total,
        "total_regle": total_regle,
        "reste":       total - total_regle,
        "statut":      statut,
        // D35 : le client de la vente — la fiche de passage creee pour
        // une vente au « Comptant », dont le code va sur le ticket.
        "client_id":   client_id,
        "client_code": code_client,
    })))
}

/// Une ligne de facture : article, unite, quantite, prix, remise, TVA.
type LigneFacturee = (String, String, f64, i64, f64, f64);

/// Une part d'une ligne de facture, telle qu'elle s'ecrit dans la vente.
struct Part {
    quantite: f64,
    prix_pratique: i64,
    montant_tva: i64,
}

/// Les lignes de vente d'une facture validee, et le total du (A9).
///
/// Le client doit ce que le papier affiche : `coeur::pieces::ligne_nette`,
/// la definition que lisent aussi l'impression et la liste. Toutes les
/// lectures recalculent SUM(prix_pratique x quantite), et le prix unitaire
/// est un entier : 2 000 vis a 15 F moins 3 % font 29 100 F, et aucun prix
/// entier ne les donne. La ligne s'ecrit alors en deux — 1 100 a 15 F et
/// 900 a 14 F — et la somme tombe juste partout, retours compris.
fn parts_de_la_facture(lignes: &[LigneFacturee], remise_globale: f64) -> (Vec<Vec<Part>>, i64) {
    use crate::coeur::calcul::{montant_ligne, parts_au_franc, repartir_au_prorata};
    use crate::coeur::pieces::{ligne_nette, LigneDeTotal};
    let mut total = 0;
    let parts = lignes
        .iter()
        .map(|(_, _, quantite, prix, remise_pct, taux)| {
            let brut = montant_ligne(*prix, *quantite);
            let ht = brut - (brut as f64 * remise_pct / 100.0).round() as i64;
            let tva = (ht as f64 * taux).round() as i64;
            let nette = ligne_nette(&LigneDeTotal { ht, tva, taux: *taux }, remise_globale);
            total += nette.ttc();
            let coupes = parts_au_franc(nette.ttc(), *quantite);
            let poids: Vec<i64> = coupes.iter().map(|(q, p)| montant_ligne(*p, *q)).collect();
            coupes
                .into_iter()
                .zip(repartir_au_prorata(nette.tva, &poids))
                .map(|((quantite, prix_pratique), montant_tva)| Part { quantite, prix_pratique, montant_tva })
                .collect()
        })
        .collect();
    (parts, total)
}

/// Le total d'une vente du comptoir, tel que la boucle d'ecriture le
/// calcule ligne par ligne (`prix_pratique × quantite`, arrondi au
/// franc) — pour juger AVANT d'ecrire (D35).
fn total_des_lignes(lignes: &[ParamsLigneInput]) -> i64 {
    lignes.iter().map(|l| (l.prix_pratique as f64 * l.quantite).round() as i64).sum()
}

pub fn valider_facture_sur_base(
    base: &mut Base,
    piece_id: String,
    mode_reglement: String,
    mode_paiement: Option<String>,
    acompte: Option<i64>,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();

    // Verifier que c'est bien une facture brouillon.
    let (client_id, type_p, statut, remise_g, depot_id_opt, numero): (
        String,
        String,
        String,
        f64,
        Option<String>,
        String,
    ) = base
        .lire_une(
            "SELECT tiers_id, type_piece, statut, remise_globale, depot_id, numero
             FROM piece_commerciale WHERE id = ?1 AND dossier_id = ?2",
            &parametres![piece_id.clone(), dossier.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<String>(2)?,
                    r.get::<f64>(3)?,
                    r.get::<Option<String>>(4)?,
                    r.get::<String>(5)?,
                ))
            },
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Pièce introuvable".to_string())?;

    if type_p != "facture" {
        return Err("Seules les factures peuvent être validées".to_string());
    }
    if statut != "brouillon" {
        return Err(format!("Facture déjà en statut '{statut}'"));
    }

    // Lire les lignes
    let lignes_raw = lire_lignes_raw_sur(base, &piece_id)?;
    if lignes_raw.is_empty() {
        return Err("La facture ne contient aucune ligne".to_string());
    }

    // Dépôt par défaut si non spécifié
    let depot_id = match depot_id_opt {
        Some(d) if !d.is_empty() => d,
        _ => base
            .lire_une(
                "SELECT id FROM depot WHERE est_defaut = 1 AND dossier_id = ?1 LIMIT 1",
                &parametres![dossier.clone()],
                |r| r.get::<String>(0),
            )
            .map_err(|e| e.0)?
            .ok_or_else(|| "Aucun magasin par défaut".to_string())?,
    };

    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur_id = id_utilisateur_par_role_sur(base, role);
    let now = maintenant_iso();

    // Le stock bouge une fois, au premier document qui constate le
    // mouvement reel — meme regle que cote SQLite (pieces.rs).
    let stock_ailleurs = crate::pieces::stock_confie_a_un_bon_sur(base, &dossier, &piece_id);

    // Ce que le papier affiche, ligne par ligne.
    let (parts, total_net) = parts_de_la_facture(&lignes_raw, remise_g);

    // D35 — une facture a un client de passage se paie en entier : le
    // comptant encaisse le total, le credit (meme avec acompte) est
    // refuse. Juge AVANT la transaction : rien a defaire.
    let client_generique = est_client_generique_sur(base, &dossier, &client_id);
    if client_generique {
        let encaisse = if mode_reglement == "comptant" { total_net } else { acompte.unwrap_or(0) };
        crate::coeur::saisie::verifier_vente_passage(&mode_reglement, total_net, encaisse)?;
    }
    juger_validation(&mode_reglement, mode_paiement.as_deref(), acompte, total_net)?;
    if mode_reglement == "credit" {
        crate::plafonds::exiger_credit_sur(base, crate::coeur::calcul::reste_exigible(total_net, acompte.unwrap_or(0)))?;
    }
    let le_comptant = client_generique && crate::passage::est_le_comptant_sur(base, &client_id);

    let mut tx = base.transaction().map_err(|e| e.0)?;

    // D35 — facture au « Comptant » : sa fiche de passage, posee sur la
    // piece AVANT l'emission (un brouillon change encore de tiers).
    let client_id = if le_comptant {
        let (id, _code) = crate::passage::creer_fiche_sur(&mut tx, &now, &auteur_id)?;
        tx.executer(
            "UPDATE piece_commerciale SET tiers_id = ?1 WHERE id = ?2 AND dossier_id = ?3",
            &parametres![id.clone(), piece_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
        id
    } else {
        client_id
    };

    // 1. Créer la vente
    let vente_id = uuid::Uuid::new_v4().to_string();
    tx.executer(
        // piece_id : SANS ce lien, regler_creance ne retrouve pas la
        // piece a passer en 'paye'.
        "INSERT INTO vente
         (id, client_id, depot_id, mode_reglement, auteur_id, statut,
          date_vente, cree_le, modifie_le, cree_par, modifie_par, origine,
          piece_id, dossier_id)
         VALUES (?1,?2,?3,?4,?5,'creance_ouverte',?6,?7,?8,?9,?10,'app',?11,?12)",
        &parametres![
            vente_id.clone(),
            client_id.clone(),
            depot_id.clone(),
            mode_reglement.clone(),
            auteur_id.clone(),
            now.clone(),
            now.clone(),
            now.clone(),
            auteur_id.clone(),
            auteur_id.clone(),
            piece_id.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;
    // Une facture validee est une vente comme une autre : le prospect
    // devient client ici aussi (D34), pas seulement au comptoir.
    prospect_devient_client_sur(&mut tx, &client_id, &dossier, &now)?;

    // 2. Insérer les lignes de vente + décrémenter le stock
    for (i, (art_id, uv_id, qte, prix_u, _remise_pct, taux_tva)) in lignes_raw.iter().enumerate() {
        // Facteur de l'unité de vente — `unite_vente` n'est pas
        // cloisonnee (D3), pas de filtre.
        let facteur: f64 = tx
            .lire_une(
                "SELECT facteur FROM unite_vente WHERE id = ?1",
                &parametres![uv_id.clone()],
                |r| r.get::<f64>(0),
            )
            .ok()
            .flatten()
            .unwrap_or(1.0);

        // Découvert : marchandise sortie au-dela du stock connu.
        let qte_base = qte * facteur;
        let dispo: f64 = tx
            .lire_une(
                "SELECT COALESCE(quantite, 0) FROM stock_depot
                 WHERE article_id = ?1 AND depot_id = ?2 AND dossier_id = ?3",
                &parametres![art_id.clone(), depot_id.clone(), dossier.clone()],
                |r| r.get::<f64>(0),
            )
            .ok()
            .flatten()
            .unwrap_or(0.0);
        // D36 : un article qui ne suit pas son stock n'est jamais a decouvert.
        let a_decouvert = crate::coeur::stock::est_a_decouvert(dispo, qte_base)
            && crate::suivi_stock::est_suivi_sur(&mut tx, art_id);

        for part in &parts[i] {
            tx.executer(
                "INSERT INTO ligne_vente
                 (id, vente_id, article_id, unite_vente_id, depot_source_id,
                  source_approvisionnement, quantite, prix_reference,
                  prix_pratique, taux_tva, montant_tva, vente_a_decouvert,
                  cree_le, origine, dossier_id)
                 VALUES (?1,?2,?3,?4,?5,'stock',?6,?7,?8,?9,?10,?12,?11,'app',?13)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    vente_id.clone(),
                    art_id.clone(),
                    uv_id.clone(),
                    depot_id.clone(),
                    part.quantite,
                    *prix_u,
                    part.prix_pratique,
                    *taux_tva,
                    part.montant_tva,
                    now.clone(),
                    a_decouvert as i64,
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }

        // Le stock suit desormais son mouvement.
        if !stock_ailleurs {
            tx.executer(
                "INSERT INTO mouvement_stock
                 (id, article_id, depot_id, type_mouvement, quantite_delta,
                  operation_id, auteur_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,?3,'vente',?4,?5,?6,?7,?8,?9,'app',?10)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    art_id.clone(),
                    depot_id.clone(),
                    -qte_base,
                    vente_id.clone(),
                    auteur_id.clone(),
                    now.clone(),
                    now.clone(),
                    auteur_id.clone(),
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;
        }
    }

    // 3. Numéro de facture lié à la vente — la table `facture` legacy
    // n'est plus alimentee : piece_commerciale est le referentiel unique.

    // 4. Paiement si comptant
    if mode_reglement == "comptant" {
        let mode_p = mode_paiement.as_deref().unwrap_or("especes");
        tx.executer(
            "INSERT INTO paiement
             (id, vente_id, montant, mode, date_paiement,
              auteur_id, cree_le, cree_par, origine, dossier_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app',?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                vente_id.clone(),
                total_net,
                mode_p,
                now.clone(),
                auteur_id.clone(),
                now.clone(),
                auteur_id.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;

        tx.executer(
            "UPDATE vente SET statut = 'payee', modifie_le = ?1 WHERE id = ?2 AND dossier_id = ?3",
            &parametres![now.clone(), vente_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;

        // Caisse — encaissement reel, session exigee.
        let session_id = crate::caisses::exiger_dans_tx(&mut tx, &dossier, None)?;
        tx.executer(
            "INSERT INTO mouvement_caisse
             (id, session_id, sens, moyen, montant, motif,
              operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
             VALUES (?1,?2,'entree',?3,?4,'vente',?5,?6,?7,?8,'app',?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                session_id,
                mode_p,
                total_net,
                vente_id.clone(),
                now.clone(),
                now.clone(),
                auteur_id.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
    } else if let Some(ac) = acompte {
        if ac > 0 {
            let mode_p = mode_paiement.as_deref().unwrap_or("especes");
            tx.executer(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement,
                  auteur_id, cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'app',?9)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    vente_id.clone(),
                    ac,
                    mode_p,
                    now.clone(),
                    auteur_id.clone(),
                    now.clone(),
                    auteur_id.clone(),
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;

            // ENTREE de caisse : l'acompte est de l'argent recu. Acompte
            // reellement encaisse : caisse ouverte exigee.
            let sid = crate::caisses::exiger_dans_tx(&mut tx, &dossier, None)?;
            tx.executer(
                "INSERT INTO mouvement_caisse
                 (id, session_id, sens, moyen, montant, motif,
                  operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                 VALUES (?1,?2,'entree',?3,?4,'vente',?5,?6,?7,?8,'app',?9)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(),
                    sid,
                    mode_p,
                    ac,
                    vente_id.clone(),
                    now.clone(),
                    now.clone(),
                    auteur_id.clone(),
                    dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;

            let statut_v = if crate::coeur::calcul::reste_exigible(total_net, ac) == 0 {
                "payee"
            } else {
                "partiellement_payee"
            };
            tx.executer(
                "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
                &parametres![statut_v, now.clone(), vente_id.clone(), dossier.clone()],
            )
            .map_err(|e| e.0)?;
        }
    }

    // 5. Statut de la piece selon ce qui est REELLEMENT encaisse.
    let encaisse: i64 = if mode_reglement == "comptant" {
        total_net
    } else {
        acompte.unwrap_or(0)
    };
    let statut_piece = if crate::coeur::calcul::reste_exigible(total_net, encaisse) == 0 {
        "paye"
    } else {
        "emis"
    };

    tx.executer(
        "UPDATE piece_commerciale
         SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
        &parametres![statut_piece, now.clone(), piece_id, dossier],
    )
    .map_err(|e| e.0)?;
    // D41 : un acompte a 5 F pres du total solde la facture, avec sa
    // trace au journal — dans cette transaction.
    if encaisse > 0 {
        crate::creances::solder_residu_sur(&mut tx, &vente_id, &auteur_id, &now)?;
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "vente_id":       vente_id,
        "numero_facture": numero,
        "total_net":      total_net,
        "statut_piece":   statut_piece,
        "statut_vente":   if crate::coeur::calcul::reste_exigible(total_net, encaisse) == 0
                          { "payee" }
                          else if encaisse > 0 { "partiellement_payee" }
                          else { "creance_ouverte" },
    }))
}

/// La facture automatique du POS, sur l'un ou l'autre moteur.
///
/// Dans UNE transaction, et une seule facture par vente (A12) : un echec
/// en route laissait une piece sans lignes, et le second essai en faisait
/// une autre, avec un autre numero. La vente est prise D'ABORD — un
/// second appel, meme simultane, attend puis rend la facture existante.
pub fn creer_facture_depuis_vente_sur_base(
    base: &mut Base,
    vente_id: String,
    client_id: String,
    mode_reglement: String,
    utilisateur_role: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let role = utilisateur_role.as_deref().unwrap_or("employe");
    let auteur_id = id_utilisateur_par_role_sur(base, role);
    let now = maintenant_iso();
    let piece_id = uuid::Uuid::new_v4().to_string();
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let prise = tx
        .executer(
            "UPDATE vente SET piece_id = ?1 WHERE id = ?2 AND dossier_id = ?3 AND piece_id IS NULL",
            &parametres![piece_id.clone(), vente_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
    if prise == 0 {
        if let Some(f) = facture_de_la_vente_sur(&mut tx, &vente_id)? {
            return Ok(f);
        }
        // Un lien vers une piece qui n'existe plus : il se remplace.
        tx.executer(
            "UPDATE vente SET piece_id = ?1 WHERE id = ?2 AND dossier_id = ?3",
            &parametres![piece_id.clone(), vente_id.clone(), dossier.clone()],
        )
        .map_err(|e| e.0)?;
    }
    // D35 : le client de la VENTE fait foi. L'ecran passe le « Comptant » ;
    // la vente, elle, est a la fiche de passage creee pour elle.
    let client_id: String = tx
        .lire_une(
            "SELECT client_id FROM vente WHERE id = ?1 AND dossier_id = ?2",
            &parametres![vente_id.clone(), dossier.clone()],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(client_id);

    // Numerotation — meme fonction que les pieces saisies manuellement.
    let numero = reserver_numero_sur(&mut tx, "facture")?;

    // Statut selon ce qui est REELLEMENT encaisse, pas selon le mode
    // annonce.
    let total_vente: i64 = tx
        .lire_une(
            "SELECT CAST(COALESCE(SUM(prix_pratique * quantite), 0) AS BIGINT)
             FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
            &parametres![vente_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .ok()
        .flatten()
        .unwrap_or(0);

    let total_paye: i64 = tx
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant), 0) AS BIGINT)
             FROM paiement WHERE vente_id = ?1 AND dossier_id = ?2",
            &parametres![vente_id.clone(), dossier.clone()],
            |r| r.get::<i64>(0),
        )
        .ok()
        .flatten()
        .unwrap_or(0);

    let statut = if total_vente > 0
        && crate::coeur::calcul::reste_exigible(total_vente, total_paye) == 0
    {
        "paye"
    } else {
        "emis"
    };
    let _ = &mode_reglement;

    tx.executer(
        "INSERT INTO piece_commerciale
         (id, type_piece, numero, statut, tiers_type, tiers_id,
          auteur_id, date_piece, remise_globale, note, cree_le, modifie_le, origine, dossier_id)
         VALUES (?1,'facture',?2,?3,'client',?4,?5,?6,0.0,?7,?8,?9,'pos',?10)",
        &parametres![
            piece_id.clone(),
            numero.clone(),
            statut,
            client_id.clone(),
            auteur_id,
            now.clone(),
            if total_paye > 0 && total_paye < total_vente {
                format!("Vente POS — acompte reçu {total_paye} F")
            } else {
                "Vente POS".to_string()
            },
            now.clone(),
            now.clone(),
            dossier.clone()
        ],
    )
    .map_err(|e| e.0)?;

    // Copier les lignes de vente -> lignes de piece.
    let lignes: Vec<(String, String, f64, i64, i64, f64)> = tx
        .lire_plusieurs(
            "SELECT lv.article_id, lv.unite_vente_id, lv.quantite,
                    lv.prix_pratique,
                    CAST(COALESCE(lv.montant_tva, 0) AS BIGINT),
                    COALESCE(lv.taux_tva, 0.0)
             FROM ligne_vente lv WHERE lv.vente_id = ?1 AND lv.dossier_id = ?2",
            &parametres![vente_id.clone(), dossier.clone()],
            |r| {
                Ok((
                    r.get::<String>(0)?,
                    r.get::<String>(1)?,
                    r.get::<f64>(2)?,
                    r.get::<i64>(3)?,
                    r.get::<i64>(4)?,
                    r.get::<f64>(5)?,
                ))
            },
        )
        .map_err(|e| e.0)?;

    for (art_id, uv_id, qte, prix, tva, taux_tva) in &lignes {
        // prix_pratique est du TTC (D8). Une ligne_piece stocke du HT,
        // comme les pieces saisies manuellement -> on convertit.
        let montant_ttc = (*prix as f64 * qte).round() as i64;
        let montant_ht = montant_ttc - *tva;
        let prix_ht = if *qte > 0.0 {
            (montant_ht as f64 / qte).round() as i64
        } else {
            *prix
        };
        tx.executer(
            "INSERT INTO ligne_piece
             (id, piece_id, article_id, unite_vente_id, quantite,
              prix_unitaire, remise_pct, remise_montant,
              taux_tva, montant_tva, montant_ht, cree_le, dossier_id)
             VALUES (?1,?2,?3,?4,?5,?6,0.0,0,?7,?8,?9,?10,?11)",
            &parametres![
                uuid::Uuid::new_v4().to_string(),
                piece_id.clone(),
                art_id.clone(),
                uv_id.clone(),
                *qte,
                prix_ht,
                *taux_tva,
                *tva,
                montant_ht,
                now.clone(),
                dossier.clone()
            ],
        )
        .map_err(|e| e.0)?;
    }

    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "piece_id": piece_id,
        "numero":   numero,
        "statut":   statut,
    }))
}

/// La facture deja liee a cette vente.
fn facture_de_la_vente_sur(acces: &mut impl Acces, vente_id: &str) -> Result<Option<serde_json::Value>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT pc.id, pc.numero, pc.statut
             FROM vente v JOIN piece_commerciale pc ON pc.id = v.piece_id
             WHERE v.id = ?1 AND v.dossier_id = ?2",
            &parametres![vente_id, dossier],
            |r| {
                Ok(serde_json::json!({
                    "piece_id": r.get::<String>(0)?,
                    "numero":   r.get::<String>(1)?,
                    "statut":   r.get::<String>(2)?,
                }))
            },
        )
        .map_err(|e| e.0)
}

// =====================================================================
//  LE REGLEMENT FOURNISSEUR, SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================
//
// La repartition est ECRITE, jamais devinee a la lecture : une ligne
// de paiement PAR facture couverte (voir `regler_dette_fournisseur`).
// Tout passe en transaction — la version SQLite n'en ouvrait pas.

/// Les factures ouvertes d'un fournisseur avec leur reste, de la plus
/// ancienne a la plus recente.
fn factures_ouvertes_sur(acces: &mut impl Acces, fournisseur_id: &str) -> Result<Vec<(String, i64)>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_plusieurs(
            "SELECT pc.id,
                    CAST(COALESCE((SELECT SUM(lp.montant_ht + lp.montant_tva)
                       FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0)
                    - COALESCE((SELECT SUM(pf.montant)
                       FROM paiement_fournisseur pf WHERE pf.piece_id = pc.id), 0)
                    AS BIGINT)
             FROM piece_commerciale pc
             WHERE pc.tiers_type = 'fournisseur' AND pc.tiers_id = ?1
               AND pc.type_piece = 'facture_fournisseur'
               AND pc.statut NOT IN ('annule', 'brouillon')
               AND pc.dossier_id = ?2
             ORDER BY pc.date_piece ASC",
            &parametres![fournisseur_id, dossier],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
        )
        .map_err(|e| e.0)
}

pub fn reallouer_globaux_sur(acces: &mut impl Acces, fournisseur_id: &str, _now: &str) -> Result<i64, String> {
    let dossier = acces.dossier().to_string();
    let globales: Vec<(String, i64, String, Option<String>, Option<String>, String, String)> = acces
        .lire_plusieurs(
            "SELECT id, montant, mode, note, auteur_id, date_paiement, cree_le
             FROM paiement_fournisseur
             WHERE fournisseur_id = ?1 AND piece_id IS NULL AND dossier_id = ?2
             ORDER BY date_paiement ASC",
            &parametres![fournisseur_id, dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?, r.get::<String>(2)?, r.get::<Option<String>>(3)?, r.get::<Option<String>>(4)?, r.get::<String>(5)?, r.get::<String>(6)?)),
        )
        .map_err(|e| e.0)?;

    let mut reparties = 0_i64;
    // `cree_le` reste celui de la saisie : c'est lui qui dit dans quelle
    // session l'argent est sorti (A6).
    for (id, montant, mode, note, auteur, date_p, saisi_le) in globales {
        // Restes relus A CHAQUE ligne : la precedente vient de les reduire.
        let ouvertes = factures_ouvertes_sur(acces, fournisseur_id)?;
        let parts = crate::coeur::calcul::repartir_reglement(montant, &ouvertes);
        // Rien d'imputable : avance legitime, laissee telle quelle.
        if parts.iter().all(|(p, _)| p.is_none()) {
            continue;
        }
        acces
            .executer(
                "DELETE FROM paiement_fournisseur WHERE id = ?1 AND dossier_id = ?2",
                &parametres![id, dossier.clone()],
            )
            .map_err(|e| e.0)?;
        for (pid, part) in &parts {
            acces
                .executer(
                    "INSERT INTO paiement_fournisseur
                     (id, fournisseur_id, montant, mode, note, auteur_id,
                      date_paiement, cree_le, origine, piece_id, dossier_id)
                     VALUES (?1,?2,?3,?4,CAST(?5 AS TEXT),CAST(?6 AS TEXT),?7,?8,'reimputation',CAST(?9 AS TEXT),?10)",
                    &parametres![
                        uuid::Uuid::new_v4().to_string(), fournisseur_id, *part, mode.clone(),
                        note.clone(), auteur.clone(), date_p.clone(), saisi_le.clone(), pid.clone(), dossier.clone()
                    ],
                )
                .map_err(|e| e.0)?;
        }
        reparties += 1;
    }
    Ok(reparties)
}

/// Recalcule le statut des factures fournisseur d'apres les paiements
/// imputes. Rend les numeros des factures desormais soldees.
pub fn imputer_paiements_fournisseur_sur(acces: &mut impl Acces, fournisseur_id: &str, now: &str) -> Result<Vec<String>, String> {
    reallouer_globaux_sur(acces, fournisseur_id, now)?;
    let dossier = acces.dossier().to_string();
    let factures: Vec<(String, String, String, i64, i64)> = acces
        .lire_plusieurs(
            "SELECT pc.id, pc.numero, pc.statut,
                    CAST(COALESCE((SELECT SUM(lp.montant_ht + lp.montant_tva)
                       FROM ligne_piece lp WHERE lp.piece_id = pc.id), 0) AS BIGINT),
                    CAST(COALESCE((SELECT SUM(pf.montant)
                       FROM paiement_fournisseur pf WHERE pf.piece_id = pc.id), 0) AS BIGINT)
             FROM piece_commerciale pc
             WHERE pc.tiers_type = 'fournisseur' AND pc.tiers_id = ?1
               AND pc.type_piece = 'facture_fournisseur'
               AND pc.statut NOT IN ('annule', 'brouillon')
               AND pc.dossier_id = ?2
             ORDER BY pc.date_piece ASC",
            &parametres![fournisseur_id, dossier.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?, r.get::<i64>(3)?, r.get::<i64>(4)?)),
        )
        .map_err(|e| e.0)?;

    let mut soldees = Vec::new();
    for (piece_id, numero, statut_actuel, total, impute) in factures {
        // Meme seuil que le cote client (D41).
        let nouveau = if total > 0 && crate::coeur::calcul::reste_exigible(total, impute) == 0 { "paye" } else { "emis" };
        if nouveau != statut_actuel {
            acces
                .executer(
                    "UPDATE piece_commerciale SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
                    &parametres![nouveau, now, piece_id, dossier.clone()],
                )
                .map_err(|e| e.0)?;
        }
        if nouveau == "paye" {
            soldees.push(numero);
        }
    }
    Ok(soldees)
}

pub fn regler_dette_fournisseur_sur_base(
    base: &mut Base,
    fournisseur_id: String,
    montant: i64,
    mode: String,
    note: Option<String>,
    piece_id: Option<String>,
) -> Result<serde_json::Value, String> {
    regler_dette_fournisseur_datee_sur_base(base, fournisseur_id, montant, mode, note, piece_id, None)
}

/// Le reglement fournisseur, avec la date de l'AFFAIRE — le jour ou on
/// a paye, quand ce n'est pas aujourd'hui. Meme regle (`coeur::dates`),
/// meme permission au serveur, meme partage que la vente : le
/// `paiement_fournisseur` porte la date de l'affaire, la SORTIE de
/// caisse garde l'instant present et dit d'ou elle vient.
pub fn regler_dette_fournisseur_datee_sur_base(
    base: &mut Base,
    fournisseur_id: String,
    montant: i64,
    mode: String,
    note: Option<String>,
    piece_id: Option<String>,
    date_paiement: Option<String>,
) -> Result<serde_json::Value, String> {
    crate::coeur::saisie::verifier_montant(montant)?; // D27
    crate::coeur::saisie::verifier_mode_encaissement(&mode)?;
    if let Some(p) = &piece_id {
        let dossier = base.dossier().to_string();
        let trouvee = base
            .lire_une(
                "SELECT type_piece, statut, tiers_id FROM piece_commerciale WHERE id = ?1 AND dossier_id = ?2",
                &parametres![p.clone(), dossier],
                |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<String>(2)?)),
            )
            .map_err(|e| e.0)?;
        juger_piece_reglee(trouvee, &fournisseur_id)?;
    }
    // Le « Fournisseur divers » n'a pas de dette : un reglement sur lui
    // sortirait de l'argent du tiroir vers personne.
    crate::coeur::tiers::refuser_si_fournisseur_divers(
        crate::achats::est_fournisseur_divers_sur(base, &fournisseur_id)?,
        "un règlement de dette",
    )?;
    let dossier = base.dossier().to_string();
    let auteur = id_utilisateur_courant_sur(base);
    let now = maintenant_iso();
    let (date_affaire, libelle_caisse) = date_du_reglement(&now, date_paiement.as_deref())?;
    // Un reglement sort de l'argent du tiroir : caisse ouverte (D46).
    let sid = crate::caisses::exiger_sur(base, None)?;

    let mut tx = base.transaction().map_err(|e| e.0)?;
    let parts: Vec<(Option<String>, i64)> = match piece_id {
        Some(pid) => vec![(Some(pid), montant)],
        None => {
            let ouvertes = factures_ouvertes_sur(&mut tx, &fournisseur_id)?;
            crate::coeur::calcul::repartir_reglement(montant, &ouvertes)
        }
    };
    for (pid, part) in &parts {
        tx.executer(
            "INSERT INTO paiement_fournisseur
             (id, fournisseur_id, montant, mode, note, auteur_id,
              date_paiement, cree_le, origine, piece_id, dossier_id)
             VALUES (?1,?2,?3,?4,CAST(?5 AS TEXT),?6,?7,?10,'app',CAST(?8 AS TEXT),?9)",
            &parametres![
                uuid::Uuid::new_v4().to_string(), fournisseur_id.clone(), *part, mode.clone(),
                note.clone(), auteur.clone(), date_affaire.clone(), pid.clone(), dossier.clone(),
                now.clone()
            ],
        )
        .map_err(|e| e.0)?;
    }
    let soldees = imputer_paiements_fournisseur_sur(&mut tx, &fournisseur_id, &now)?;

    // La sortie de caisse reste a l'instant present : l'argent sort du
    // tiroir maintenant. Le libelle dit de quel jour vient ce reglement.
    tx.executer(
        "INSERT INTO mouvement_caisse
         (id, session_id, sens, moyen, montant, motif, libelle,
          operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
         VALUES (?1,?2,'sortie',?3,?4,'reglement_fournisseur',CAST(?9 AS TEXT),?5,?6,?6,?7,'app',?8)",
        &parametres![uuid::Uuid::new_v4().to_string(), sid, mode.clone(), montant, fournisseur_id.clone(), now.clone(), auteur.clone(), dossier.clone(), libelle_caisse.clone()],
    )
    .map_err(|e| e.0)?;
    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'paiement_fournisseur','fournisseur',?2,?3,?4,'app',?5,?6)",
        &parametres![
            uuid::Uuid::new_v4().to_string(), fournisseur_id, auteur,
            format!(r#"{{"montant":{},"mode":"{}"}}"#, montant, mode), now, dossier
        ],
    );
    tx.valider().map_err(|e| e.0)?;
    Ok(serde_json::json!({ "montant": montant, "soldees": soldees }))
}

// =====================================================================
//  L'ENCAISSEMENT SUR UNE VENTE, SUR L'UN OU L'AUTRE MOTEUR
// =====================================================================

/// Un paiement sur une vente existante, dans une transaction : le
/// paiement, le statut et la caisse vont ensemble ou pas du tout.
/// Meme porte, sur `Base` : passe par `regler_creance_datee_sur_base` (D27).
pub fn enregistrer_paiement_sur_base(
    base: &mut Base,
    vente_id: String,
    montant: i64,
    mode: String,
    utilisateur_role: Option<String>,
) -> Result<(), String> {
    crate::creances::regler_creance_datee_sur_base(base, vente_id, montant, mode, utilisateur_role, None)
        .map(|_| ())
}
