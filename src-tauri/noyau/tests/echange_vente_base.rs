//! D75 : l'article pris en echange est une vraie vente. La valeur de
//! l'article rendu la paie, la dette le suit, et il peut revenir a son tour.
//! Chaque scenario verifie stock, caisse, dette, chiffre et journaux.
//!
//!   cargo test -p gescom-noyau --test echange_vente_base
//!   GESCOM_PG=postgresql://…/gescom_test cargo test -p gescom-noyau --test echange_vente_base -- --test-threads=1

mod commun;

use commun::*;
use gescom_noyau::argent::{self, ParamsLigneInput};
use gescom_noyau::base::Base;
use gescom_noyau::parametres;
use gescom_noyau::retours::{self, ArticlePris, ArticleRendu};
use gescom_noyau::{avoirs, chantiers, cheques, creances, journal, journaux_comptables, passage, pieces, rapports, tableau_bord};
use serde_json::Value;

/// Histoires tirees au hasard (toujours les memes) ; une base neuve chacune.
/// `ECHANGE_GRAINES=13-300` en joue d'autres.
fn graines() -> std::ops::RangeInclusive<u64> {
    let lire = |t: &str| t.trim().parse::<u64>().ok();
    match std::env::var("ECHANGE_GRAINES").ok().as_deref().and_then(|t| t.split_once('-')).map(|(a, b)| (lire(a), lire(b))) {
        Some((Some(a), Some(b))) => a..=b,
        _ => 1..=12,
    }
}

/// Prix de la demo : le kilo de sucre et le kilo de riz.
const SUCRE: i64 = 800;
const RIZ: i64 = 600;

struct Boutique {
    base: Base,
    client: String,
    s0: f64,
    r0: f64,
}

fn boutique(passant: bool) -> Boutique {
    let mut base = base_avec_demo();
    ouvrir_caisse(&mut base);
    let client = if passant { client_generique(&mut base) } else { client_reel(&mut base) };
    let (s0, r0) = (en_stock(&mut base, "Sucre"), en_stock(&mut base, "Riz local"));
    Boutique { base, client, s0, r0 }
}

fn en_stock(base: &mut Base, nom: &str) -> f64 {
    let (a, depot) = (article_unite(base, nom), depot_defaut(base));
    stock(base, &a.0, &depot)
}

fn texte(base: &mut Base, sql: &str, id: &str) -> String {
    base.lire_une(sql, &parametres![id], |r| r.get::<String>(0)).unwrap().unwrap()
}

fn jour() -> String {
    gescom_noyau::utils::maintenant_iso()[..10].to_string()
}

impl Boutique {
    /// `quantite` kg de sucre, `verse` en especes, le reste a credit.
    fn vendre(&mut self, quantite: f64, verse: i64, tva: Option<f64>) -> String {
        let (sucre, depot) = (article_unite(&mut self.base, "Sucre"), depot_defaut(&mut self.base));
        let total = (sucre.3 as f64 * quantite).round() as i64;
        argent::creer_vente_sur_base(
            &mut self.base, self.client.clone(), depot.clone(), if verse >= total { "comptant" } else { "credit" }.into(),
            vec![ParamsLigneInput {
                article_id: sucre.0, unite_vente_id: sucre.1, depot_source_id: depot,
                source_approvisionnement: "stock".into(), quantite, facteur: 1.0,
                prix_reference: sucre.3, prix_pratique: sucre.3, taux_tva: tva, a_decouvert: None,
            }],
            None, (verse > 0).then_some(verse), (verse > 0).then(|| "especes".into()), None,
        )
        .expect("vente")["vente_id"].as_str().unwrap().to_string()
    }

    fn ligne(&mut self, vente: &str) -> String {
        let dossier = self.base.dossier().to_string();
        self.base
            .lire_une("SELECT id FROM ligne_vente WHERE vente_id = ?1 AND dossier_id = ?2", &parametres![vente, dossier], |r| r.get::<String>(0))
            .unwrap()
            .unwrap()
    }

    fn geste(&mut self, cle: Option<&str>, vente: &str, quantite: f64, mode: &str, pris: Option<(&str, f64)>, reste: Option<&str>) -> Result<Value, String> {
        let rendu = vec![ArticleRendu { ligne_vente_id: self.ligne(vente), quantite }];
        let pris = pris.map(|(nom, q)| {
            let a = article_unite(&mut self.base, nom);
            ArticlePris { article_id: a.0, unite_vente_id: a.1, quantite: q }
        });
        retours::enregistrer_retour_groupe_avec_cle_sur_base(
            &mut self.base, cle.map(str::to_string), vente.into(), rendu, mode.into(), Some("especes".into()),
            pris.into_iter().collect(), reste.map(str::to_string), Some("especes".into()),
        )
    }

    /// Rend `quantite` de la vente et prend `(article, quantite)` ; rend la
    /// vente nee de l'echange.
    fn echanger(&mut self, vente: &str, quantite: f64, pris: (&str, f64)) -> (Value, String) {
        let r = self.geste(None, vente, quantite, "echange", Some(pris), Some("remboursement")).expect("échange");
        let numero = r["numero_facture"].as_str().expect("la facture de l'article pris").to_string();
        let v = texte(&mut self.base, "SELECT v.id FROM vente v JOIN piece_commerciale p ON p.id = v.piece_id WHERE p.numero = ?1", &numero);
        (r, v)
    }

    fn rembourser(&mut self, vente: &str, quantite: f64) -> Value {
        self.geste(None, vente, quantite, "remboursement", None, None).expect("retour")
    }

    fn du(&mut self, vente: &str) -> i64 {
        compter(
            &mut self.base,
            "SELECT CAST(COALESCE((SELECT SUM(prix_pratique * quantite) FROM ligne_vente WHERE vente_id = ?1), 0)
                       - COALESCE((SELECT SUM(montant) FROM paiement WHERE vente_id = ?1), 0) AS BIGINT)",
            &parametres![vente],
        )
    }

    /// Ce qu'une vente nee d'un echange tient encore d'une premiere vente qui
    /// n'est pas payee : cet argent-la ne doit pas sortir.
    fn jamais_entre(&mut self, vente: &str) -> i64 {
        let avant: Option<(String, i64)> = self.base
            .lire_une(
                "SELECT rt.vente_id, CAST(SUM(CASE WHEN a.origine LIKE '%repris' THEN -a.montant ELSE a.montant END) AS BIGINT)
                 FROM avoir a JOIN retour rt ON rt.id = a.retour_id
                 WHERE a.vente_utilisation_id = ?1 AND a.origine LIKE 'echange%' GROUP BY rt.vente_id",
                &parametres![vente], |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
            )
            .unwrap();
        avant.map_or(0, |(premiere, tenu)| self.du(&premiere).max(0).min(tenu))
    }

    fn statut(&mut self, vente: &str) -> String {
        texte(&mut self.base, "SELECT statut FROM vente WHERE id = ?1", vente)
    }

    fn tiroir(&mut self) -> i64 {
        compter(
            &mut self.base,
            "SELECT CAST(COALESCE(SUM(CASE WHEN sens = 'entree' THEN montant ELSE -montant END), 0) AS BIGINT) FROM mouvement_caisse",
            &[],
        )
    }

    fn compte(&mut self, compte: &str) -> i64 {
        let j = jour();
        let tout = journaux_comptables::ecritures_sur(&mut self.base, &j, &j, None, true).unwrap();
        for e in &tout {
            assert_eq!(e.lignes.iter().map(|l| l.debit - l.credit).sum::<i64>(), 0, "{} déséquilibrée", e.libelle);
        }
        tout.iter().flat_map(|e| e.lignes.iter()).filter(|l| l.compte == compte).map(|l| l.debit - l.credit).sum()
    }

    /// Le chiffre, partout pareil ; le tiroir ; la dette du client ; ce qui
    /// est sorti du magasin (sucre, riz).
    fn verifier(&mut self, quoi: &str, chiffre: i64, tiroir: i64, dette: i64, sortis: (f64, f64)) {
        let r = tableau_bord::lire_resume_dashboard_sur(&mut self.base, None).unwrap();
        assert_eq!(r["ca_jour"], chiffre, "{quoi} : le tableau de bord");
        assert_eq!(r["total_creances"], dette, "{quoi} : les créances");
        let cahier = journal::lire_journal_du_jour_sur_base(&mut self.base, None, None).unwrap();
        assert_eq!(cahier["totaux"]["ca_jour"], chiffre, "{quoi} : le cahier du jour");
        let mois = rapports::lire_rapport_ca_mensuel_sur_base(&mut self.base, Some(1)).unwrap();
        let m = mois.iter().find(|m| m["mois"] == jour()[..7]).expect("le mois");
        assert_eq!(m["ca"], chiffre, "{quoi} : le chiffre du mois");
        assert_eq!(m["creances"], dette, "{quoi} : les créances du mois");
        assert_eq!(self.tiroir(), tiroir, "{quoi} : le tiroir");
        assert_eq!(self.compte("571"), tiroir, "{quoi} : la caisse du comptable");
        assert_eq!(self.compte("411"), dette, "{quoi} : le client chez le comptable");
        assert_eq!(-self.compte("701") - self.compte("4431"), chiffre, "{quoi} : les ventes du comptable");
        let (s, z) = (en_stock(&mut self.base, "Sucre"), en_stock(&mut self.base, "Riz local"));
        assert_eq!((self.s0 - s, self.r0 - z), sortis, "{quoi} : le stock");
    }
}

/// La chemise a 10 000, le pantalon a 12 000 : le client ajoute 2 000. Puis
/// le pantalon revient.
#[test]
fn un_article_plus_cher_se_vend_puis_revient() {
    for passant in [false, true] {
        let mut b = boutique(passant);
        let v = b.vendre(1.0, SUCRE, None);
        b.verifier("vendu", SUCRE, SUCRE, 0, (1.0, 0.0));
        let (r, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
        assert_eq!((r["reliquat"].as_i64(), r["part_creance"].as_i64()), (Some(SUCRE - 2 * RIZ), Some(0)));
        b.verifier("échangé", 2 * RIZ, 2 * RIZ, 0, (0.0, 2.0));
        assert_eq!(b.statut(&n), "payee");
        let f = texte(&mut b.base, "SELECT piece_id FROM vente WHERE id = ?1", &n);
        assert_eq!(statut_piece(&mut b.base, &f), "paye", "la facture du pantalon");

        // Le riz revient : tout l'argent du client lui revient.
        let r = b.rembourser(&n, 2.0);
        assert_eq!((r["part_especes"].as_i64(), r["part_avoir"].as_i64()), (Some(2 * RIZ), Some(0)));
        b.verifier("tout rendu", 0, 0, 0, (0.0, 0.0));
        assert!(b.geste(None, &v, 1.0, "remboursement", None, None).is_err(), "le sucre est déjà revenu");
    }
}

#[test]
fn un_article_moins_cher_rend_la_difference() {
    let mut b = boutique(true);
    let v = b.vendre(1.0, SUCRE, None);
    let (r, n) = b.echanger(&v, 1.0, ("Riz local", 1.0));
    assert_eq!(r["reliquat"], SUCRE - RIZ);
    b.verifier("échangé", RIZ, RIZ, 0, (0.0, 1.0));
    b.rembourser(&n, 1.0);
    b.verifier("rendu", 0, 0, 0, (0.0, 0.0));
}

/// Rien n'etait paye : la dette passe de la chemise au pantalon.
#[test]
fn la_dette_suit_l_article_pris() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, 0, None);
    let (r, n) = b.echanger(&v, 2.0, ("Riz local", 1.0));
    assert_eq!((r["part_creance"].as_i64(), r["reliquat"].as_i64()), (Some(2 * SUCRE - RIZ), Some(0)), "la dette en moins");
    assert_eq!((b.du(&v), b.du(&n)), (0, RIZ));
    assert_eq!((b.statut(&v).as_str(), b.statut(&n).as_str()), ("payee", "creance_ouverte"));
    b.verifier("moins cher", RIZ, 0, RIZ, (0.0, 1.0));

    // Rendu sans avoir paye : plus de dette, et pas un franc ne sort.
    let r = b.rembourser(&n, 1.0);
    assert_eq!((r["part_creance"].as_i64(), r["part_especes"].as_i64()), (Some(RIZ), Some(0)));
    b.verifier("rendu", 0, 0, 0, (0.0, 0.0));

    // Plus cher : il ajoute la difference, et doit le reste.
    let v = b.vendre(1.0, 0, None);
    let (r, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    assert_eq!((r["part_creance"].as_i64(), r["reliquat"].as_i64()), (Some(0), Some(SUCRE - 2 * RIZ)));
    b.verifier("plus cher", 2 * RIZ, 2 * RIZ - SUCRE, SUCRE, (0.0, 2.0));
    assert_eq!(b.statut(&n), "partiellement_payee");
    creances::regler_creance_sur_base(&mut b.base, n.clone(), SUCRE, "especes".into(), None).unwrap();
    b.verifier("réglé", 2 * RIZ, 2 * RIZ, 0, (0.0, 2.0));
}

/// Paye en partie : 2 kg de sucre, 1 000 F verses, contre 1 kg de riz.
#[test]
fn un_acompte_paie_d_abord_l_article_pris() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, 1_000, None);
    let (r, n) = b.echanger(&v, 2.0, ("Riz local", 1.0));
    assert_eq!(r["reliquat"], 1_000 - RIZ, "le trop-versé lui revient");
    b.verifier("échangé", RIZ, RIZ, 0, (0.0, 1.0));
    assert_eq!((b.du(&v), b.du(&n)), (0, 0));
}

/// D15 : ce qui a ete paye avec un avoir ne devient jamais des especes,
/// meme en passant par un echange.
#[test]
fn un_avoir_ne_devient_pas_de_l_argent_par_un_echange() {
    let mut b = boutique(false);
    let v = b.vendre(1.0, 0, None);
    avoirs::accorder_avoir_client_sur_base(&mut b.base, b.client.clone(), SUCRE, "geste".into(), None).unwrap();
    avoirs::appliquer_avoir_vente_sur_base(&mut b.base, v.clone(), b.client.clone(), SUCRE).unwrap();
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    assert_eq!(b.tiroir(), 2 * RIZ - SUCRE, "le complément");
    let r = b.rembourser(&n, 2.0);
    assert_eq!((r["part_especes"].as_i64(), r["part_avoir"].as_i64()), (Some(2 * RIZ - SUCRE), Some(SUCRE)));
    assert_eq!(b.tiroir(), 0);
    assert_eq!(avoirs::total_avoirs_client_sur_base(&mut b.base, b.client.clone()).unwrap(), SUCRE, "son avoir lui revient");
}

/// Deux articles, un echange : l'argent deja passe sur la nouvelle vente ne
/// ressort pas une seconde fois avec l'autre article.
#[test]
fn l_argent_reporte_ne_se_rend_pas_deux_fois() {
    let mut b = boutique(false);
    // 2 kg : l'un paye en especes, l'autre avec un avoir.
    let v = b.vendre(2.0, SUCRE, None);
    avoirs::accorder_avoir_client_sur_base(&mut b.base, b.client.clone(), SUCRE, "geste".into(), None).unwrap();
    avoirs::appliquer_avoir_vente_sur_base(&mut b.base, v.clone(), b.client.clone(), SUCRE).unwrap();
    let (_, n) = b.echanger(&v, 1.0, ("Sucre", 1.0));
    let a = b.rembourser(&v, 1.0)["part_especes"].as_i64().unwrap();
    let c = b.rembourser(&n, 1.0)["part_especes"].as_i64().unwrap();
    assert_eq!(a + c, SUCRE, "un seul kilo avait été payé en argent");
    assert_eq!(b.tiroir(), 0);
    assert_eq!(avoirs::total_avoirs_client_sur_base(&mut b.base, b.client.clone()).unwrap(), SUCRE);
}

#[test]
fn un_echange_s_echange_encore() {
    let mut b = boutique(true);
    let v = b.vendre(1.0, SUCRE, None);
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    let (r, m) = b.echanger(&n, 2.0, ("Sucre", 1.0));
    assert_eq!(r["reliquat"], 2 * RIZ - SUCRE);
    b.verifier("revenu au sucre", SUCRE, SUCRE, 0, (1.0, 0.0));
    // Une partie seulement, puis le reste.
    b.rembourser(&m, 0.5);
    b.verifier("la moitié", SUCRE / 2, SUCRE / 2, 0, (0.5, 0.0));
    b.rembourser(&m, 0.5);
    b.verifier("tout", 0, 0, 0, (0.0, 0.0));
}

/// La TVA suit : celle du sucre sort, celle du riz entre, au taux de chaque
/// article et sur le prix TTC du comptoir.
#[test]
fn la_tva_suit_l_echange() {
    let mut b = boutique(true);
    let riz = article_unite(&mut b.base, "Riz local");
    b.base.executer("UPDATE article SET taux_tva_defaut = 0.18 WHERE id = ?1", &parametres![riz.0]).unwrap();
    let v = b.vendre(1.0, SUCRE, Some(0.18));
    let (r, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    let ttc = 2 * (RIZ as f64 * 1.18).round() as i64;
    assert_eq!(r["reliquat"], SUCRE - ttc, "le prix du comptoir, TVA comprise");
    b.verifier("échangé", ttc, ttc, 0, (0.0, 2.0));
    let tva = |b: &mut Boutique| {
        let r = rapports::lire_rapport_tva_sur_base(&mut b.base, jour(), format!("{}T23:59:59", jour())).unwrap();
        let t = r["total_tva"].as_i64().unwrap();
        assert_eq!(-b.compte("4431"), t, "le comptable et le rapport disent pareil");
        t
    };
    assert_eq!(tva(&mut b), (ttc as f64 * 0.18 / 1.18).round() as i64, "la seule TVA du riz");
    b.rembourser(&n, 2.0);
    assert_eq!(tva(&mut b), 0);
}

/// Annuler l'une ou l'autre facture apres l'echange.
#[test]
fn une_facture_annulee_apres_un_echange_tombe_juste() {
    // La nouvelle : tout l'argent revient, le sucre reste rendu.
    let mut b = boutique(false);
    let v = b.vendre(1.0, SUCRE, None);
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    let annuler = |b: &mut Boutique, vente: &str| {
        let f = texte(&mut b.base, "SELECT piece_id FROM vente WHERE id = ?1", vente);
        pieces::annuler_facture_par_avoir_sur_base(
            &mut b.base, f, Some("remboursement".into()), Some("especes".into()), Some("erreur".into()),
        )
        .expect("annulation");
    };
    annuler(&mut b, &n);
    b.verifier("la nouvelle annulée", 0, 0, 0, (0.0, 0.0));

    // L'ancienne, 2 kg dont un echange : l'autre kilo revient, le riz reste vendu.
    let mut b = boutique(false);
    let v = b.vendre(2.0, 2 * SUCRE, None);
    let client = b.client.clone();
    argent::creer_facture_depuis_vente_sur_base(&mut b.base, v.clone(), client, "comptant".into(), None).unwrap();
    b.echanger(&v, 1.0, ("Riz local", 1.0));
    b.verifier("échangé", SUCRE + RIZ, SUCRE + RIZ, 0, (1.0, 1.0));
    annuler(&mut b, &v);
    b.verifier("l'ancienne annulée", RIZ, RIZ, 0, (0.0, 1.0));
}

#[test]
fn le_meme_echange_envoye_deux_fois_ne_vend_qu_une_fois() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, SUCRE, None);
    let k = uuid::Uuid::new_v4().to_string();
    let un = b.geste(Some(&k), &v, 2.0, "echange", Some(("Riz local", 2.0)), Some("remboursement")).unwrap();
    // Un reglement passe entre les deux envois ne change pas la reponse.
    let n = texte(&mut b.base, "SELECT v.id FROM vente v JOIN piece_commerciale p ON p.id = v.piece_id WHERE p.numero = ?1", un["numero_facture"].as_str().unwrap());
    let reste = b.du(&n);
    assert_eq!(reste, 2 * RIZ - SUCRE);
    creances::regler_creance_sur_base(&mut b.base, n, reste, "especes".into(), None).unwrap();
    let deux = b.geste(Some(&k), &v, 2.0, "echange", Some(("Riz local", 2.0)), Some("remboursement")).unwrap();
    for champ in ["montant_credit", "part_creance", "reliquat", "numero_avoir", "numero_facture"] {
        assert_eq!(un[champ], deux[champ], "{champ}");
    }
    assert_eq!(deux["deja_enregistree"], true);
    b.verifier("une seule fois", 2 * RIZ, 2 * RIZ, 0, (0.0, 2.0));
    let autre = b.geste(Some(&k), &v, 2.0, "echange", Some(("Riz local", 1.0)), None).unwrap_err();
    assert!(autre.contains("déjà enregistré"), "{autre}");
}

#[test]
fn la_valeur_reportee_n_est_pas_un_reglement_qui_s_annule() {
    let mut b = boutique(false);
    let v = b.vendre(1.0, SUCRE, None);
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    let p = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1 AND mode = 'avoir'", &n);
    let refus = creances::annuler_reglement_sur_base(&mut b.base, p, "erreur".into(), true, None).unwrap_err();
    assert!(refus.contains("échange"), "{refus}");
    b.verifier("rien n'a bougé", 2 * RIZ, 2 * RIZ, 0, (0.0, 2.0));
}

/// Le paiement de la premiere vente se defait APRES l'echange : cheque
/// rejete, ou reglement saisi par erreur. L'article pris revient : le client
/// n'a rien verse, il ne recoit rien et ne doit plus rien.
#[test]
fn un_paiement_defait_apres_l_echange_ne_fait_rien_sortir() {
    for (par_cheque, annuler) in [(true, false), (false, false), (true, true), (false, true)] {
        let quoi = format!("chèque {par_cheque}, facture annulée {annuler}");
        let mut b = boutique(false);
        let v = b.vendre(1.0, 0, None);
        let moyen = if par_cheque { "cheque" } else { "especes" };
        creances::regler_creance_sur_base(&mut b.base, v.clone(), SUCRE, moyen.into(), None).unwrap();
        let p = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1", &v);
        let cheque = par_cheque.then(|| cheques::enregistrer_cheque_sur_base(
            &mut b.base, None, Some(v.clone()), "12".into(), "BDM".into(), None, SUCRE, None, None,
        ).unwrap());
        let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
        match cheque {
            Some(c) => { cheques::changer_statut_cheque_sur_base(&mut b.base, c, "rejete".into(), None).unwrap(); }
            None => { creances::annuler_reglement_sur_base(&mut b.base, p, "erreur de saisie".into(), false, None).unwrap(); }
        }
        assert_eq!((b.du(&v), b.du(&n)), (SUCRE, 0), "{quoi} : le sucre est de nouveau dû");
        let t = b.tiroir();
        if annuler {
            let f = texte(&mut b.base, "SELECT piece_id FROM vente WHERE id = ?1", &n);
            pieces::annuler_facture_par_avoir_sur_base(
                &mut b.base, f, Some("remboursement".into()), Some("especes".into()), Some("erreur".into()),
            )
            .unwrap();
        } else {
            let r = b.rembourser(&n, 2.0);
            assert_eq!((r["part_creance"].as_i64(), r["part_especes"].as_i64()), (Some(SUCRE), Some(2 * RIZ - SUCRE)), "{quoi}");
        }
        assert_eq!(t - b.tiroir(), 2 * RIZ - SUCRE, "{quoi} : le complément seul, il l'avait versé");
        assert_eq!((b.du(&v), b.compte("411"), b.compte("701")), (0, 0, 0), "{quoi} : plus rien entre nous");
    }
}

/// D'echange en echange, on remonte a la premiere vente ; et un second
/// article pris ne se rend pas pour de l'argent jamais entre.
#[test]
fn la_dette_rouverte_se_retrouve_de_loin() {
    let mut b = boutique(false);
    let v = b.vendre(1.0, SUCRE, None);
    let p = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1", &v);
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    let (_, m) = b.echanger(&n, 2.0, ("Sucre", 2.0));
    creances::annuler_reglement_sur_base(&mut b.base, p, "erreur".into(), false, None).unwrap();
    let t = b.tiroir();
    // Le premier kilo eteint la dette, le second rend ce qu'il a ajoute.
    assert_eq!(b.rembourser(&m, 1.0)["part_especes"], 0);
    assert_eq!(b.du(&v), 0);
    assert_eq!(b.rembourser(&m, 1.0)["part_especes"], SUCRE);
    assert_eq!(t - b.tiroir(), SUCRE);
    assert_eq!((b.compte("411"), b.compte("701")), (0, 0));
}

/// Les cas trouves a la relecture : l'ordre des retours ne change pas ce
/// que le client recoit, et un avoir ne devient pas des especes quand le
/// cheque qui l'accompagnait est rejete.
#[test]
fn un_paiement_defait_rend_a_chacun_sa_forme() {
    for nouvelle_d_abord in [true, false] {
        let mut b = boutique(false);
        let v = b.vendre(2.0, SUCRE, None);
        creances::regler_creance_sur_base(&mut b.base, v.clone(), SUCRE, "especes".into(), None).unwrap();
        let p = texte(&mut b.base, "SELECT MIN(id) FROM paiement WHERE vente_id = ?1", &v);
        let (_, n) = b.echanger(&v, 1.0, ("Sucre", 1.0));
        creances::annuler_reglement_sur_base(&mut b.base, p, "erreur".into(), false, None).unwrap();
        for x in if nouvelle_d_abord { [&n, &v] } else { [&v, &n] } {
            b.rembourser(x, 1.0);
        }
        b.verifier("tout rendu", 0, 0, 0, (0.0, 0.0));
    }

    // Moitie avoir, moitie argent annule ensuite.
    let mut b = boutique(false);
    let v = b.vendre(1.0, SUCRE / 2, None);
    let p = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1", &v);
    avoirs::accorder_avoir_client_sur_base(&mut b.base, b.client.clone(), SUCRE / 2, "geste".into(), None).unwrap();
    avoirs::appliquer_avoir_vente_sur_base(&mut b.base, v.clone(), b.client.clone(), SUCRE / 2).unwrap();
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    creances::annuler_reglement_sur_base(&mut b.base, p, "erreur".into(), false, None).unwrap();
    let r = b.rembourser(&n, 2.0);
    assert_eq!((r["part_especes"].as_i64(), r["part_avoir"].as_i64()), (Some(2 * RIZ - SUCRE), Some(SUCRE / 2)));
    assert_eq!(b.tiroir(), 0);
    // Le complement est deja rendu : l'annuler ne le rend pas deux fois.
    let c = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1 AND mode = 'especes'", &n);
    assert!(creances::annuler_reglement_sur_base(&mut b.base, c, "encore".into(), true, None).is_err());
    assert_eq!(b.tiroir(), 0);
}

/// La premiere vente annulee alors que son paiement etait defait : ce que
/// l'article pris valait n'a jamais ete paye, rien ne sort.
#[test]
fn une_premiere_vente_annulee_ne_finance_pas_l_article_pris() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, 2 * SUCRE, None);
    let client = b.client.clone();
    argent::creer_facture_depuis_vente_sur_base(&mut b.base, v.clone(), client, "comptant".into(), None).unwrap();
    let p = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1", &v);
    let (_, n) = b.echanger(&v, 1.0, ("Sucre", 1.0));
    creances::annuler_reglement_sur_base(&mut b.base, p, "erreur".into(), false, None).unwrap();
    let f = texte(&mut b.base, "SELECT piece_id FROM vente WHERE id = ?1", &v);
    pieces::annuler_facture_par_avoir_sur_base(&mut b.base, f, Some("remboursement".into()), Some("especes".into()), Some("erreur".into())).unwrap();
    assert_eq!(b.tiroir(), 0);
    let r = b.rembourser(&n, 1.0);
    assert_eq!((r["part_especes"].as_i64(), r["part_avoir"].as_i64(), b.tiroir()), (Some(0), Some(0), 0));
}

/// Des gestes au hasard — ventes, reglements, avoirs, echanges, retours,
/// reglements annules — puis tout revient au magasin, dans le desordre. Quoi
/// qu'il se soit passe, il n'a plus rien a nous : ce qu'il a en avoir est
/// dans le tiroir, ou c'est lui qui nous le doit (un reglement annule apres
/// qu'on le lui a rendu). Sans reglement annule, il ne doit rien.
#[test]
fn aucun_franc_ne_se_cree_ni_ne_se_perd() {
    for graine in graines() {
        let mut b = boutique(false);
        let mut x: u64 = graine * 7_919;
        let mut tirer = |n: u64| {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (x >> 33) % n
        };
        let (mut accorde, mut defaits) = (0, 0);
        let mut recit: Vec<String> = Vec::new();
        for tour in 0..40 {
            let fin = tour >= 14;
            let ventes: Vec<(String, f64)> = b.base
                .lire_plusieurs(
                    "SELECT lv.vente_id, CAST(lv.quantite - COALESCE((SELECT SUM(rt.quantite) FROM retour rt WHERE rt.ligne_vente_id = lv.id), 0) AS DOUBLE PRECISION)
                     FROM ligne_vente lv ORDER BY lv.cree_le, lv.id", &[], |r| Ok((r.get::<String>(0)?, r.get::<f64>(1)?)),
                )
                .unwrap();
            let rendables: Vec<&(String, f64)> = ventes.iter().filter(|v| v.1 > 0.0).collect();
            if fin && rendables.is_empty() {
                break;
            }
            let geste = if fin { 4 } else { tirer(7) };
            if geste == 0 || rendables.is_empty() {
                let q = 1 + tirer(3);
                let verse = [0, 400, q as i64 * SUCRE][tirer(3) as usize];
                b.vendre(q as f64, verse, None);
                recit.push(format!("vend {q} sucre, {verse} versés"));
                continue;
            }
            let (v, reste) = rendables[tirer(rendables.len() as u64) as usize].clone();
            let q = (1 + tirer(reste as u64)) as f64;
            let du = b.du(&v);
            let client = b.client.clone();
            match geste {
                1 if du > 0 => {
                    let m = if tirer(2) == 0 { du } else { 100.min(du) };
                    creances::regler_creance_sur_base(&mut b.base, v.clone(), m, "especes".into(), None).unwrap();
                    recit.push(format!("règle {m} sur {}", &v[..4]));
                }
                2 if du > 0 => {
                    let m = 200.min(du);
                    avoirs::accorder_avoir_client_sur_base(&mut b.base, client.clone(), m, "geste".into(), None).unwrap();
                    accorde += m;
                    avoirs::appliquer_avoir_vente_sur_base(&mut b.base, v.clone(), client, m).unwrap();
                    recit.push(format!("paie {m} par avoir sur {}", &v[..4]));
                }
                3 | 5 => {
                    let (nom, n) = (["Sucre", "Riz local"][tirer(2) as usize], 1 + tirer(3));
                    let garde = ["remboursement", "avoir"][tirer(2) as usize];
                    b.geste(None, &v, q, "echange", Some((nom, n as f64)), Some(garde)).unwrap();
                    recit.push(format!("échange {q} de {} contre {n} {nom} ({garde})", &v[..4]));
                }
                4 => {
                    let mode = ["remboursement", "avoir_conserve"][tirer(2) as usize];
                    let r = b.geste(None, &v, q, mode, None, None).unwrap();
                    recit.push(format!("rend {q} de {} ({mode})", &v[..4]));
                    if r["part_client"].as_i64().unwrap() > 0 {
                        assert_eq!(b.jamais_entre(&v), 0, "rendu avant que l'argent d'origine soit entré — graine {graine}\n  {}", recit.join("\n  "));
                    }
                }
                6 => {
                    let p: Option<String> = b.base
                        .lire_une(
                            "SELECT p.id FROM paiement p WHERE p.vente_id = ?1 AND p.montant > 0 AND p.mode NOT IN ('retour')
                               AND p.origine <> 'echange' AND NOT EXISTS (SELECT 1 FROM paiement a WHERE a.annule_paiement_id = p.id)
                             ORDER BY p.cree_le, p.id LIMIT 1", &parametres![v.clone()], |r| r.get::<String>(0),
                        )
                        .unwrap();
                    if let Some(p) = p {
                        let avec = tirer(2) == 0;
                        let ok = creances::annuler_reglement_sur_base(&mut b.base, p, "essai".into(), avec, None).is_ok();
                        defaits += ok as i64;
                        recit.push(format!("annule un règlement de {} (rembourse {avec}) : {ok}", &v[..4]));
                    }
                }
                _ => {}
            }
        }
        let histoire = format!("graine {graine}\n  {}", recit.join("\n  "));
        let dette = compter(
            &mut b.base,
            "SELECT CAST(COALESCE((SELECT SUM(prix_pratique * quantite) FROM ligne_vente), 0)
                       - COALESCE((SELECT SUM(montant) FROM paiement), 0) AS BIGINT)", &[],
        );
        let ouverts = avoirs::total_avoirs_client_sur_base(&mut b.base, b.client.clone()).unwrap();
        assert_eq!(b.tiroir() + dette, ouverts - accorde, "le compte n'y est pas — {histoire}");
        assert!(dette >= 0 && (defaits > 0 || dette == 0), "la dette ({dette}) — {histoire}");
        // Un reglement annule APRES avoir ete rendu en especes : l'argent est
        // deja sorti, son avoir couvre le trou. Sans cela, jamais.
        assert!(defaits > 0 || ouverts >= accorde, "un avoir est devenu de l'argent — {histoire}");
        assert_eq!(b.compte("571"), b.tiroir(), "le comptable — {histoire}");
        assert_eq!(b.compte("411"), dette, "le client chez le comptable — {histoire}");
        assert_eq!((en_stock(&mut b.base, "Sucre"), en_stock(&mut b.base, "Riz local")), (b.s0, b.r0), "le stock — {histoire}");
    }
}

/// Une creance perdue le reste en changeant de vente : elle ne revient pas
/// en silence dans les creances (D71).
#[test]
fn une_creance_perdue_reste_perdue_apres_un_echange() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, 0, None);
    chantiers::marquer_irrecouvrable_sur_base(&mut b.base, v.clone(), "parti".into()).unwrap();
    let (_, n) = b.echanger(&v, 1.0, ("Sucre", 1.0));
    assert_eq!((b.statut(&v).as_str(), b.statut(&n).as_str()), ("irrecouvrable", "irrecouvrable"));
    assert!(creances::lire_creances_ouvertes_sur_base(&mut b.base, None).unwrap().is_empty());
    let perdues = chantiers::lire_irrecouvrable_sur_base(&mut b.base).unwrap();
    let total: i64 = perdues.iter().map(|p| p["montant_perdu"].as_i64().unwrap()).sum();
    assert_eq!((perdues.len(), total), (2, 2 * SUCRE), "le même total perdu");
    assert!(perdues.iter().all(|p| p["motif"] == "parti"));
    assert_eq!((b.compte("6511"), b.compte("411")), (2 * SUCRE, 0));
    // Tout rendu : plus rien de perdu.
    b.rembourser(&n, 1.0);
    b.rembourser(&v, 1.0);
    assert!(chantiers::lire_irrecouvrable_sur_base(&mut b.base).unwrap().is_empty());
    b.verifier("tout rendu", 0, 0, 0, (0.0, 0.0));
}

/// L'argent recu ne se compte qu'une fois : ni le mois, ni le passant, ni la
/// facture ne prennent la valeur de l'article rendu pour un second paiement.
#[test]
fn l_argent_recu_ne_se_compte_qu_une_fois() {
    let mut b = boutique(true);
    let v = b.vendre(1.0, SUCRE, None);
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 2.0));
    let mois = rapports::lire_rapport_ca_mensuel_sur_base(&mut b.base, Some(1)).unwrap();
    assert_eq!(mois[0]["encaisse"], 2 * RIZ);
    let depots = gescom_noyau::depots::lire_resume_par_depot_sur_base(&mut b.base, None, None).unwrap();
    assert_eq!(depots.iter().map(|d| d["encaisse"].as_i64().unwrap()).sum::<i64>(), 2 * RIZ);
    let passants = passage::lire_passages_sur(&mut b.base, None).unwrap();
    assert_eq!(passants[0]["paye"], 2 * RIZ);
    let f = texte(&mut b.base, "SELECT piece_id FROM vente WHERE id = ?1", &n);
    let t = pieces::lire_donnees_piece_sur_base(&mut b.base, f).unwrap()["totaux"].clone();
    assert_eq!((t["regle_par_echange"].as_i64(), t["regle_par_avoir"].as_i64(), t["encaisse"].as_i64()), (Some(SUCRE), Some(0), Some(2 * RIZ - SUCRE)));
    let p = texte(&mut b.base, "SELECT id FROM paiement WHERE vente_id = ?1 AND mode = 'avoir'", &n);
    let refus = creances::lire_donnees_recu_sur_base(&mut b.base, p, "client".into()).unwrap_err();
    assert!(refus.contains("reçu"), "{refus}");
}

/// La dette qui passe garde son echeance.
#[test]
fn l_echeance_suit_la_dette() {
    let mut b = boutique(false);
    let v = b.vendre(1.0, 0, None);
    let client = b.client.clone();
    argent::creer_facture_depuis_vente_sur_base(&mut b.base, v.clone(), client, "credit".into(), None).unwrap();
    b.base.executer("UPDATE piece_commerciale SET date_echeance = '2020-01-31'", &[]).unwrap();
    let retard = |b: &mut Boutique| tableau_bord::lire_resume_dashboard_sur(&mut b.base, None).unwrap()["nb_creances_en_retard"].as_i64().unwrap();
    assert_eq!(retard(&mut b), 1);
    b.echanger(&v, 1.0, ("Riz local", 1.0));
    assert_eq!(retard(&mut b), 1, "l'ancienne est soldée, la nouvelle est en retard");
}

/// D50 : qui repart avec un article est revenu.
#[test]
fn un_client_parti_revient_par_un_echange() {
    let mut b = boutique(false);
    let v = b.vendre(1.0, SUCRE, None);
    b.base.executer("UPDATE client SET parti_le = '2026-01-01', raison_sortie = 'prix' WHERE id = ?1", &parametres![b.client.clone()]).unwrap();
    b.echanger(&v, 1.0, ("Riz local", 1.0));
    let partis = compter(&mut b.base, "SELECT CAST(COUNT(*) AS BIGINT) FROM client WHERE parti_le IS NOT NULL", &[]);
    assert_eq!(partis, 0);
}

/// Un echange d'avant D75 garde sa regle : son remplacement n'est dans
/// aucune vente, il ne se deduit donc pas du chiffre.
#[test]
fn un_ancien_echange_garde_sa_regle() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, 2 * SUCRE, None);
    b.rembourser(&v, 1.0);
    let ca = |b: &mut Boutique| tableau_bord::lire_resume_dashboard_sur(&mut b.base, None).unwrap()["ca_jour"].as_i64().unwrap();
    assert_eq!(ca(&mut b), SUCRE);
    b.base.executer("UPDATE retour SET mode_resolution = 'echange'", &[]).unwrap();
    assert_eq!(ca(&mut b), 2 * SUCRE);
}

/// Refuse a la fin (caisse fermee) : ni vente, ni facture, ni stock.
#[test]
fn un_echange_refuse_ne_laisse_rien() {
    let mut b = boutique(false);
    let v = b.vendre(1.0, 0, None);
    let sid = texte(&mut b.base, "SELECT id FROM session_caisse WHERE statut = ?1", "ouverte");
    gescom_noyau::caisse::fermer_session_caisse_sur(&mut b.base, sid, 0).unwrap();
    let refus = b.geste(None, &v, 1.0, "echange", Some(("Riz local", 2.0)), None).unwrap_err();
    assert!(refus.contains("CAISSE_FERMEE"), "{refus}");
    assert_eq!(compter(&mut b.base, "SELECT CAST(COUNT(*) AS BIGINT) FROM vente", &[]), 1);
    assert_eq!(compter(&mut b.base, "SELECT CAST(COUNT(*) AS BIGINT) FROM piece_commerciale", &[]), 0);
    b.verifier("rien", SUCRE, 0, SUCRE, (1.0, 0.0));
}

#[test]
fn tout_ce_qui_change_ici_passe_le_detecteur() {
    let mut b = boutique(false);
    let v = b.vendre(2.0, SUCRE, Some(0.18));
    b.base.auditer(true);
    let k = uuid::Uuid::new_v4().to_string();
    for _ in 0..2 {
        b.geste(Some(&k), &v, 1.0, "echange", Some(("Riz local", 1.0)), Some("avoir")).unwrap();
    }
    b.base.auditer(false);
    let (_, n) = b.echanger(&v, 1.0, ("Riz local", 3.0));
    let ligne = b.ligne(&n);
    b.base.auditer(true);
    retours::enregistrer_retour_groupe_sur_base(
        &mut b.base, n, vec![ArticleRendu { ligne_vente_id: ligne, quantite: 1.0 }], "remboursement".into(),
        Some("especes".into()), vec![], None, None,
    )
    .unwrap();
    let j = jour();
    journaux_comptables::ecritures_sur(&mut b.base, &j, &j, None, true).unwrap();
}
