//! Utilitaires partagés.

/// Retourne l'horodatage ISO 8601 actuel en heure locale.
pub fn maintenant_iso() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f").to_string()
}

/// La cle qu'un ecran tire pour un geste : un uuid, ou rien. Mise en
/// forme : la meme cle ecrite en majuscules est le meme geste. `quoi` :
/// « de vente », « de retour ».
pub fn cle_de_geste(cle: Option<String>, quoi: &str) -> Result<Option<String>, String> {
    match cle.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => Ok(None),
        Some(c) => uuid::Uuid::parse_str(c)
            .map(|u| Some(u.to_string()))
            .map_err(|_| format!("Clé {quoi} illisible : un uuid est attendu.")),
    }
}

/// Nombre de jours ecoules depuis une date ISO (`AAAA-MM-JJ...`).
///
/// C'est le travail que `julianday('now') - julianday(x)` faisait en
/// SQL — une fonction qui n'existe pas sur PostgreSQL. En Rust, le
/// meme calcul vaut sur les deux moteurs, et il est testable sans base.
/// Une date illisible compte pour zero jour : mieux vaut un cheque qui
/// parait frais qu'un ecran qui casse.
pub fn jours_depuis(iso: &str) -> i64 {
    let Some(jour) = iso.get(..10) else { return 0 };
    let Ok(d) = chrono::NaiveDate::parse_from_str(jour, "%Y-%m-%d") else { return 0 };
    (chrono::Local::now().date_naive() - d).num_days()
}

#[cfg(test)]
mod tests_jours {
    use super::jours_depuis;

    #[test]
    fn aujourd_hui_vaut_zero() {
        let j = chrono::Local::now().format("%Y-%m-%dT10:00:00").to_string();
        assert_eq!(jours_depuis(&j), 0);
    }

    #[test]
    fn une_date_vieille_de_vingt_jours() {
        let d = chrono::Local::now().date_naive() - chrono::Duration::days(20);
        assert_eq!(jours_depuis(&d.format("%Y-%m-%d").to_string()), 20);
    }

    #[test]
    fn une_date_illisible_vaut_zero() {
        assert_eq!(jours_depuis("n'importe quoi"), 0);
        assert_eq!(jours_depuis(""), 0);
    }
}
