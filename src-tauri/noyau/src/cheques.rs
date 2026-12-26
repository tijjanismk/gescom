//! Chèques reçus — suivi de l'encaissement.
//!
//! Un paiement par chèque n'est pas de l'argent : c'est une promesse.
//! Le commerçant doit savoir lesquels sont déposés, encaissés, rejetés,
//! et lesquels dorment dans un tiroir depuis trois semaines.
//!
//! Le chèque N'ENTRE PAS dans le rapprochement de caisse — comme le
//! mobile money, il n'est pas dans le tiroir (cf. D29). Il figure
//! seulement dans les totaux par moyen.
//!
//! Cycle :
//!   recu -> depose -> encaisse
//!               \\-> rejete  (le paiement est annulé, la créance rouvre)

use crate::utils::maintenant_iso;

// `cheque_recu` n'est pas cloisonnee ; `vente`, `paiement`, `journal`
// le sont. L'age d'un cheque se calcule en Rust (`utils::jours_depuis`)
// : `julianday` n'existe pas sur PostgreSQL.

use crate::base::{Acces, Base};
use crate::parametres;

/// Enregistre un chèque, rattaché au paiement qui l'a créé.
#[allow(clippy::too_many_arguments)]
pub fn enregistrer_cheque_sur_base(
    base: &mut Base,
    paiement_id: Option<String>,
    vente_id: Option<String>,
    numero: String,
    banque: String,
    tireur: Option<String>,
    montant: i64,
    date_emission: Option<String>,
    date_echeance: Option<String>,
) -> Result<String, String> {
    if numero.trim().is_empty() {
        return Err("Le numéro du chèque est obligatoire".to_string());
    }
    if banque.trim().is_empty() {
        return Err("La banque est obligatoire".to_string());
    }
    if montant <= 0 {
        return Err("Le montant doit être positif".to_string());
    }
    let now = maintenant_iso();
    let id = uuid::Uuid::new_v4().to_string();

    // D72 : en simplifie, la fiche suit un reglement qui existe, du montant
    // que le SERVEUR a ecrit : celui de l'ecran peut venir d'une liste
    // perimee, et une fiche sans reglement resterait « pas encaissee ».
    let simplifie = crate::edition::lire_sur(base)?.simplifie();
    let (paiement_id, vente_id, montant) = if simplifie {
        let (p, v, m) = reglement_sans_fiche_sur(base, paiement_id, vente_id, montant)?;
        (Some(p), Some(v), m)
    } else {
        (paiement_id, vente_id, montant)
    };

    let deja: Vec<Option<String>> = base
        .lire_plusieurs(
            "SELECT vente_id FROM cheque_recu
             WHERE numero = ?1 AND banque = ?2 AND statut <> 'rejete'",
            &parametres![numero.trim(), banque.trim()],
            |r| r.get::<Option<String>>(0),
        )
        .map_err(|e| e.0)?;
    let permis = match (&vente_id, simplifie) {
        (Some(v), true) => meme_client_autre_vente_sur(base, v, &deja)?,
        _ => false,
    };
    if !deja.is_empty() && !permis {
        return Err(format!(
            "Le chèque n° {} de {} est déjà enregistré.",
            numero.trim(),
            banque.trim()
        ));
    }

    // L'ecran de vente n'envoie que la vente (D71).
    let paiement_id = match (&paiement_id, &vente_id) {
        (None, Some(v)) => paiement_par_cheque_sur(base, v, montant, false)?,
        _ => paiement_id,
    };

    base.executer(
        "INSERT INTO cheque_recu
         (id, paiement_id, vente_id, numero, banque, tireur, montant,
          date_emission, date_echeance, statut, cree_le, modifie_le, origine)
         VALUES (?1,CAST(?2 AS TEXT),CAST(?3 AS TEXT),?4,?5,CAST(?6 AS TEXT),?7,
                 CAST(?8 AS TEXT),CAST(?9 AS TEXT),'recu',?10,?10,'app')",
        &parametres![
            id.clone(), paiement_id, vente_id, numero.trim(), banque.trim(),
            tireur, montant, date_emission, date_echeance, now
        ],
    )
    .map_err(|e| e.0)?;
    Ok(id)
}

/// Les reglements par cheque sans fiche du dossier, tenus ni annules.
const SANS_FICHE: &str = "FROM paiement p
     JOIN vente v ON v.id = p.vente_id AND v.dossier_id = ?1
     WHERE p.dossier_id = ?1 AND p.mode = 'cheque' AND p.montant > 0 AND v.statut <> 'annulee'
       AND NOT EXISTS (SELECT 1 FROM paiement a WHERE a.annule_paiement_id = p.id AND a.dossier_id = ?1)
       AND NOT EXISTS (SELECT 1 FROM cheque_recu ch WHERE ch.paiement_id = p.id)";

/// Le reglement (id, vente, montant) que cette fiche vient suivre : celui
/// que l'ecran nomme, sinon celui de la vente — du meme montant d'abord,
/// sinon le dernier ecrit.
fn reglement_sans_fiche_sur(
    base: &mut Base,
    paiement_id: Option<String>,
    vente_id: Option<String>,
    montant: i64,
) -> Result<(String, String, i64), String> {
    let dossier = base.dossier().to_string();
    base.lire_une(
        &format!(
            "SELECT p.id, p.vente_id, p.montant {SANS_FICHE}
               AND (p.id = ?2 OR (CAST(?2 AS TEXT) IS NULL AND p.vente_id = ?3))
             ORDER BY CASE WHEN p.montant = ?4 THEN 0 ELSE 1 END, p.cree_le DESC, p.id LIMIT 1"
        ),
        &parametres![dossier, paiement_id, vente_id, montant],
        |r| Ok((r.get::<String>(0)?, r.get::<String>(1)?, r.get::<i64>(2)?)),
    )
    .map_err(|e| e.0)?
    .ok_or_else(|| "Aucun règlement par chèque n'attend son numéro sur cette vente.".to_string())
}

/// Un cheque peut payer deux factures du MEME client : il garde son
/// numero. Ailleurs, un numero deja pris est une double saisie.
fn meme_client_autre_vente_sur(base: &mut Base, vente_id: &str, deja: &[Option<String>]) -> Result<bool, String> {
    let dossier = base.dossier().to_string();
    let mut client_de = |v: &str| {
        base.lire_une("SELECT client_id FROM vente WHERE id = ?1 AND dossier_id = ?2", &parametres![v, dossier.clone()], |r| {
            r.get::<Option<String>>(0)
        })
        .map(Option::flatten)
        .map_err(|e| e.0)
    };
    let Some(client) = client_de(vente_id)? else { return Ok(false) };
    for autre in deja {
        match autre {
            Some(v) if v != vente_id && client_de(v)?.as_ref() == Some(&client) => {}
            _ => return Ok(false),
        }
    }
    Ok(!crate::passage::est_le_comptant_sur(base, &client))
}

/// Les reglements par cheque qui attendent leur numero (D72, simplifie) :
/// un compte sans le droit des cheques, une reponse perdue.
fn a_completer_sur(base: &mut Base) -> Result<Vec<serde_json::Value>, String> {
    if !crate::edition::lire_sur(base)?.simplifie() {
        return Ok(Vec::new());
    }
    let dossier = base.dossier().to_string();
    base.lire_plusieurs(
        &format!(
            "SELECT p.id, p.vente_id, p.montant, p.cree_le,
                    COALESCE((SELECT c.nom FROM client c WHERE c.id = v.client_id), '—'),
                    (SELECT pc.numero FROM piece_commerciale pc WHERE pc.id = v.piece_id AND pc.dossier_id = ?1)
             {SANS_FICHE} ORDER BY p.cree_le, p.id"
        ),
        &parametres![dossier],
        |r| {
            Ok(serde_json::json!({
                "paiement_id": r.get::<String>(0)?,
                "vente_id":    r.get::<String>(1)?,
                "montant":     r.get::<i64>(2)?,
                "cree_le":     r.get::<String>(3)?,
                "client":      r.get::<String>(4)?,
                "facture":     r.get::<Option<String>>(5)?,
            }))
        },
    )
    .map_err(|e| e.0)
}

/// Le paiement que ce chèque a fait sur cette vente : en mode chèque, du
/// même montant, ni annulé, ni déjà celui d'un autre chèque. `None` : la
/// vente n'a pas été payée par lui.
///
/// Sans ce lien, un chèque rejeté laissait la vente « payée » : la dette du
/// client disparaissait, alors que l'écran promettait qu'elle se rouvre.
///
/// `avec_la_vente` : seulement le paiement écrit EN MÊME TEMPS que la
/// vente. Pour un chèque d'avant D71, le seul qu'il ait pu faire : un
/// règlement par chèque venu ensuite est celui d'un autre chèque.
fn paiement_par_cheque_sur(
    acces: &mut impl Acces,
    vente_id: &str,
    montant: i64,
    avec_la_vente: bool,
) -> Result<Option<String>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_une(
            "SELECT p.id FROM paiement p
             WHERE p.vente_id = ?1 AND p.dossier_id = ?2 AND p.mode = 'cheque' AND p.montant = ?3
               AND NOT EXISTS (SELECT 1 FROM paiement a WHERE a.annule_paiement_id = p.id AND a.dossier_id = ?2)
               AND NOT EXISTS (SELECT 1 FROM cheque_recu ch WHERE ch.paiement_id = p.id)
               AND (CAST(?4 AS BIGINT) = 0
                    OR p.cree_le = (SELECT v.cree_le FROM vente v WHERE v.id = ?1 AND v.dossier_id = ?2))
             ORDER BY p.cree_le, p.id LIMIT 1",
            &parametres![vente_id, dossier, montant, i64::from(avec_la_vente)],
            |r| r.get::<String>(0),
        )
        .map_err(|e| e.0)
}

/// Chèques, filtrables par statut.
pub fn lire_cheques_sur_base(base: &mut Base, statut: Option<String>) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let dep: Option<String> = match statut {
        Some(s) if !s.is_empty() && s != "tous" => Some(s),
        _ => None,
    };

    let cheques: Vec<serde_json::Value> = base
        .lire_plusieurs(
            "SELECT ch.id, ch.numero, ch.banque, COALESCE(ch.tireur,''),
                    ch.montant, ch.date_emission, ch.date_echeance, ch.statut,
                    ch.cree_le, COALESCE(c.nom, '—'),
                    CASE WHEN ch.motif_rejet = ?3 THEN 1 ELSE 0 END
             FROM cheque_recu ch
             LEFT JOIN vente v ON v.id = ch.vente_id AND v.dossier_id = ?2
             LEFT JOIN client c ON c.id = v.client_id
             WHERE (CAST(?1 AS TEXT) IS NULL OR ch.statut = ?1)
             ORDER BY
               CASE ch.statut WHEN 'recu' THEN 0 WHEN 'depose' THEN 1 ELSE 2 END,
               COALESCE(ch.date_echeance, ch.cree_le)",
            &parametres![dep, dossier, RENDU_AU_CLIENT],
            |r| {
                let cree_le: String = r.get::<String>(8)?;
                Ok(serde_json::json!({
                    "id":            r.get::<String>(0)?,
                    "numero":        r.get::<String>(1)?,
                    "banque":        r.get::<String>(2)?,
                    "tireur":        r.get::<String>(3)?,
                    "montant":       r.get::<i64>(4)?,
                    "date_emission": r.get::<Option<String>>(5)?,
                    "date_echeance": r.get::<Option<String>>(6)?,
                    "statut":        r.get::<String>(7)?,
                    "jours_detention": crate::utils::jours_depuis(&cree_le),
                    "cree_le":       cree_le,
                    "client":        r.get::<String>(9)?,
                    "rendu_au_client": r.get::<i64>(10)? != 0,
                }))
            },
        )
        .map_err(|e| e.0)?;

    let en_attente: i64 = base
        .lire_une(
            "SELECT CAST(COALESCE(SUM(montant),0) AS BIGINT) FROM cheque_recu
             WHERE statut IN ('recu','depose')",
            &[],
            |r| r.get::<i64>(0),
        )
        .map_err(|e| e.0)?
        .unwrap_or(0);

    // Un cheque garde plus de 15 jours perd sa valeur de recours.
    let nb_dormants = cheques
        .iter()
        .filter(|c| c["statut"] == "recu" && c["jours_detention"].as_i64().unwrap_or(0) > 15)
        .count();

    Ok(serde_json::json!({
        "cheques": cheques,
        "a_completer": a_completer_sur(base)?,
        "total_en_attente": en_attente,
        "nb_dormants": nb_dormants,
    }))
}

/// Fait avancer un chèque dans son cycle.
///
/// Un rejet ANNULE le paiement : la créance du client se rouvre. C'est
/// le seul cas où de l'argent déjà compté disparaît.
pub fn changer_statut_cheque_sur_base(
    base: &mut Base,
    cheque_id: String,
    statut: String,
    motif: Option<String>,
) -> Result<serde_json::Value, String> {
    let dossier = base.dossier().to_string();
    let now = maintenant_iso();

    let (ancien, paiement_id, vente_id, montant): (String, Option<String>, Option<String>, i64) = base
        .lire_une(
            "SELECT statut, paiement_id, vente_id, montant FROM cheque_recu WHERE id = ?1",
            &parametres![cheque_id.clone()],
            |r| Ok((r.get::<String>(0)?, r.get::<Option<String>>(1)?, r.get::<Option<String>>(2)?, r.get::<i64>(3)?)),
        )
        .map_err(|e| e.0)?
        .ok_or_else(|| "Chèque introuvable".to_string())?;

    crate::coeur::etats::changer_cheque(&ancien, &statut)?;
    // Un cheque enregistre avant D71 n'a pas son paiement : on le retrouve.
    let paiement_id = match (&paiement_id, &vente_id) {
        (None, Some(v)) if statut == "rejete" => paiement_par_cheque_sur(base, v, montant, true)?,
        _ => paiement_id,
    };
    // Reglement deja annule a la main : voir la version Connection.
    let deja_defait = match &paiement_id {
        Some(p) => {
            base.lire_une(
                "SELECT COUNT(*) FROM paiement WHERE annule_paiement_id = ?1 AND dossier_id = ?2",
                &parametres![p.clone(), dossier.clone()],
                |r| r.get::<i64>(0),
            )
            .map_err(|e| e.0)?
            .unwrap_or(0)
                > 0
        }
        None => false,
    };
    let paiement_id = paiement_id.filter(|_| !deja_defait);

    let libelle = format!("Chèque rejeté{}", motif.as_deref().map(|m| format!(" — {m}")).unwrap_or_default());
    let mut tx = base.transaction().map_err(|e| e.0)?;
    let creance_rouverte = appliquer_statut_sur(
        &mut tx, cheque_id, ancien, statut.clone(), motif, paiement_id.clone(), vente_id.clone(), montant, libelle, now,
    )?;
    tx.valider().map_err(|e| e.0)?;

    Ok(serde_json::json!({
        "statut": statut,
        "montant": montant,
        "creance_rouverte": creance_rouverte,
        // Une vente annulee ou perdue ne revient pas en creance, mais son
        // paiement par cheque, lui, est bien defait : l'ecran le dit.
        "paiement_annule": statut == "rejete" && paiement_id.is_some() && vente_id.is_some(),
    }))
}

/// Ecrit le nouveau statut d'un cheque et ce qu'il entraine, DANS la
/// transaction de l'appelant. Rejete : le paiement se contre-passe, le
/// livre de caisse aussi, et la vente suit. Rend « la creance s'est
/// rouverte ».
#[allow(clippy::too_many_arguments)]
fn appliquer_statut_sur(
    tx: &mut impl Acces,
    cheque_id: String,
    ancien: String,
    statut: String,
    motif: Option<String>,
    paiement_id: Option<String>,
    vente_id: Option<String>,
    montant: i64,
    libelle: String,
    now: String,
) -> Result<bool, String> {
    let dossier = tx.dossier().to_string();
    tx.executer(
        "UPDATE cheque_recu SET statut = ?1, motif_rejet = CAST(?2 AS TEXT), modifie_le = ?3 WHERE id = ?4",
        &parametres![statut.clone(), motif.clone(), now.clone(), cheque_id.clone()],
    )
    .map_err(|e| e.0)?;

    let mut creance_rouverte = false;
    if statut == "rejete" {
        // Contre-passation, pas suppression — voir la version Connection.
        let auteur = crate::argent::id_utilisateur_courant_sur(tx);
        if let (Some(pid), Some(vid)) = (&paiement_id, &vente_id) {
            tx.executer(
                "INSERT INTO paiement
                 (id, vente_id, montant, mode, date_paiement, auteur_id,
                  cree_le, cree_par, origine, annule_paiement_id, dossier_id)
                 VALUES (?1, ?2, ?3, 'cheque', ?4, ?5, ?4, ?5, 'rejet_cheque', ?6, ?7)",
                &parametres![
                    uuid::Uuid::new_v4().to_string(), vid.clone(), -montant, now.clone(),
                    auteur.clone(), pid.clone(), dossier.clone()
                ],
            )
            .map_err(|e| e.0)?;

            let ouverte: Option<String> = tx
                .lire_une(
                    "SELECT id FROM session_caisse WHERE statut = 'ouverte' AND dossier_id = ?1 LIMIT 1",
                    &parametres![dossier.clone()],
                    |r| r.get::<String>(0),
                )
                .ok()
                .flatten();
            let session = match ouverte {
                Some(s) => Some(s),
                None => tx
                    .lire_une(
                        "SELECT session_id FROM mouvement_caisse
                         WHERE operation_id = ?1 AND moyen = 'cheque' AND sens = 'entree' AND dossier_id = ?2
                         ORDER BY cree_le DESC LIMIT 1",
                        &parametres![vid.clone(), dossier.clone()],
                        |r| r.get::<String>(0),
                    )
                    .ok()
                    .flatten(),
            };
            if let Some(sid) = session {
                tx.executer(
                    "INSERT INTO mouvement_caisse
                     (id, session_id, sens, moyen, montant, motif, libelle,
                      operation_id, date_mouvement, cree_le, cree_par, origine, dossier_id)
                     VALUES (?1,?2,'sortie','cheque',?3,'cheque_rejete',?4,?5,?6,?6,?7,'app',?8)",
                    &parametres![
                        uuid::Uuid::new_v4().to_string(), sid, montant,
                        libelle.clone(),
                        vid.clone(), now.clone(), auteur, dossier.clone()
                    ],
                )
                .map_err(|e| e.0)?;
            }
        }
        if let Some(vid) = &vente_id {
            let total: i64 = tx
                .lire_une(
                    "SELECT CAST(COALESCE(SUM(prix_pratique*quantite),0) AS BIGINT)
                     FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2",
                    &parametres![vid.clone(), dossier.clone()],
                    |r| r.get::<i64>(0),
                )
                .map_err(|e| e.0)?
                .unwrap_or(0);
            let paye: i64 = tx
                .lire_une(
                    "SELECT CAST(COALESCE(SUM(montant),0) AS BIGINT)
                     FROM paiement WHERE vente_id = ?1 AND dossier_id = ?2",
                    &parametres![vid.clone(), dossier.clone()],
                    |r| r.get::<i64>(0),
                )
                .map_err(|e| e.0)?
                .unwrap_or(0);
            let st = match crate::coeur::calcul::statut_vente(total, paye) {
                crate::coeur::calcul::StatutVente::Payee => "payee",
                crate::coeur::calcul::StatutVente::PartiellementPayee => "partiellement_payee",
                crate::coeur::calcul::StatutVente::CreanceOuverte => "creance_ouverte",
            };
            // Une vente annulee ou sortie des comptes le reste.
            let actuel: String = tx
                .lire_une(
                    "SELECT statut FROM vente WHERE id = ?1 AND dossier_id = ?2",
                    &parametres![vid.clone(), dossier.clone()],
                    |r| r.get::<String>(0),
                )
                .map_err(|e| e.0)?
                .ok_or_else(|| "Vente introuvable".to_string())?;
            let st = crate::coeur::etats::statut_apres_paiement_defait(&actuel, st);
            tx.executer(
                "UPDATE vente SET statut = ?1, modifie_le = ?2 WHERE id = ?3 AND dossier_id = ?4",
                &parametres![st, now.clone(), vid.clone(), dossier.clone()],
            )
            .map_err(|e| e.0)?;
            // La piece liee redevient 'emis' si la vente n'est plus soldee.
            if st != "payee" {
                let _ = tx.executer(
                    "UPDATE piece_commerciale SET statut = 'emis', modifie_le = ?1
                     WHERE id = (SELECT piece_id FROM vente WHERE id = ?2)
                       AND statut = 'paye' AND dossier_id = ?3",
                    &parametres![now.clone(), vid.clone(), dossier.clone()],
                );
            }
            creance_rouverte = matches!(st, "creance_ouverte" | "partiellement_payee");
        }
    }

    let _ = tx.executer(
        "INSERT INTO journal
         (id, type_evenement, entite_type, entite_id, auteur_id,
          ancien_valeur, nouveau_valeur, origine, date_evenement, dossier_id)
         VALUES (?1,'cheque_statut','cheque_recu',?2,NULL,?3,?4,'app',?5,?6)",
        &parametres![uuid::Uuid::new_v4().to_string(), cheque_id, ancien, statut.clone(), now, dossier],
    );
    Ok(creance_rouverte)
}

/// Un cheque de cette vente que la banque n'a pas encore paye.
pub struct EnAttente {
    /// Sa fiche. `None` : le reglement par cheque n'en a pas (un compte
    /// sans le droit des cheques, une reponse perdue).
    fiche: Option<String>,
    pub numero: String,
    pub montant: i64,
    /// `recu` (dans le tiroir) ou `depose` (a la banque).
    pub statut: String,
    /// Une autre facture est payee par le meme cheque.
    partage: bool,
    paiement_id: String,
}

impl EnAttente {
    /// Pourquoi ce cheque ne se rend pas au client (`None` : il se rend).
    pub fn empeche(&self) -> Option<String> {
        use crate::coeur::edition as regle;
        if self.sans_fiche() {
            Some(regle::cheque_sans_fiche())
        } else if self.statut != "recu" {
            Some(regle::cheque_a_la_banque(&self.numero))
        } else if self.partage {
            Some(regle::cheque_partage(&self.numero))
        } else {
            None
        }
    }

    pub fn sans_fiche(&self) -> bool {
        self.fiche.is_none()
    }
}

/// Les paiements par cheque de la vente que la banque n'a pas payes : fiche
/// ni encaissee ni rejetee, ou PAS de fiche — rien ne dit alors qu'il a ete
/// encaisse. `cheque_recu` n'a pas de dossier : la vente le donne.
pub fn en_attente_sur(acces: &mut impl Acces, vente_id: &str) -> Result<Vec<EnAttente>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_plusieurs(
            "SELECT ch.id, COALESCE(ch.numero, 'sans numéro'), p.montant, COALESCE(ch.statut, 'recu'), p.id,
                    (SELECT COUNT(*) FROM cheque_recu x
                     WHERE x.numero = ch.numero AND x.banque = ch.banque AND x.id <> ch.id AND x.statut <> 'rejete')
             FROM paiement p
             LEFT JOIN cheque_recu ch ON ch.paiement_id = p.id
             WHERE p.vente_id = ?1 AND p.dossier_id = ?2 AND p.mode = 'cheque' AND p.montant > 0
               AND (ch.id IS NULL OR ch.statut IN ('recu', 'depose'))
               AND NOT EXISTS (SELECT 1 FROM paiement a WHERE a.annule_paiement_id = p.id AND a.dossier_id = ?2)
             ORDER BY p.cree_le, p.id",
            &parametres![vente_id, dossier],
            |r| {
                Ok(EnAttente {
                    fiche: r.get::<Option<String>>(0)?,
                    numero: r.get::<String>(1)?,
                    montant: r.get::<i64>(2)?,
                    statut: r.get::<String>(3)?,
                    paiement_id: r.get::<String>(4)?,
                    partage: r.get::<i64>(5)? > 0,
                })
            },
        )
        .map_err(|e| e.0)
}

/// D72 : le client reprend son cheque, qui n'est jamais alle a la banque.
/// Il se contre-passe comme un rejet, avec son motif : la vente redevient
/// due, et le retour qui suit eteint cette dette au lieu de sortir des
/// billets. Un cheque depose, partage ou sans fiche ne se rend pas. Rend (numero, montant).
pub(crate) fn rendre_au_client_sur(
    tx: &mut impl Acces,
    vente_id: &str,
    maintenant: &str,
) -> Result<Vec<(String, i64)>, String> {
    let mut rendus = Vec::new();
    for ch in en_attente_sur(tx, vente_id)? {
        if let Some(raison) = ch.empeche() {
            return Err(raison);
        }
        let Some(fiche) = ch.fiche else { continue };
        appliquer_statut_sur(
            tx, fiche, ch.statut, "rejete".into(), Some(RENDU_AU_CLIENT.into()), Some(ch.paiement_id),
            Some(vente_id.to_string()), ch.montant, format!("Chèque n° {} rendu au client", ch.numero), maintenant.to_string(),
        )?;
        rendus.push((ch.numero, ch.montant));
    }
    Ok(rendus)
}

/// Le motif d'un cheque repris par le client : il n'a pas ete refuse par la
/// banque, l'ecran Cheques le dit autrement.
pub const RENDU_AU_CLIENT: &str = "Rendu au client";

/// Les cheques rendus par le geste de `date` sur cette vente, relus pour un
/// second envoi (`None` : tous, pour le papier de la facture).
pub(crate) fn rendus_sur(acces: &mut impl Acces, vente_id: &str, date: Option<&str>) -> Result<Vec<(String, i64)>, String> {
    let dossier = acces.dossier().to_string();
    acces
        .lire_plusieurs(
            "SELECT ch.numero, -a.montant
             FROM paiement a
             JOIN cheque_recu ch ON ch.paiement_id = a.annule_paiement_id
             WHERE a.vente_id = ?1 AND a.dossier_id = ?2 AND a.origine = 'rejet_cheque'
               AND ch.motif_rejet = ?3
               AND (CAST(?4 AS TEXT) IS NULL OR a.date_paiement = ?4)
             ORDER BY a.cree_le, a.id",
            &parametres![vente_id, dossier, RENDU_AU_CLIENT, date.map(str::to_string)],
            |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
        )
        .map_err(|e| e.0)
}
